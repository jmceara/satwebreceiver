# User guide — GOES HRIT reception

How to receive the HRIT/EMWIN broadcast of a GOES-R satellite (GOES-16, GOES-18, GOES-19) and where the
received products go. Everything is done in the web interface and in `satwebreceiver.json`; no other
program is run.

## What you need

- A receiver that delivers at least **1.854 million samples per second** (two samples per symbol) and
  passes about **1.2 MHz** around 1694.1 MHz. The Airspy Mini at 3 MS/s is the receiver the reference
  recordings were made with.
- An antenna, a filter and a low-noise amplifier for 1.7 GHz pointed at the satellite. If the amplifier is
  powered through the cable, read the Bias-T rules first: [SDR configuration](sdr-configuration.md).
- The receiver connected and configured (sample rate, gain). Its frequency does not need to be set: the
  application tunes it from the satellite profile when the reception starts.

A recorded IQ file can be used instead of a receiver, to check the station without a signal:
[IQ recording](iq-recording.md).

## 1. Choose the satellite

Open **Satellite Manager**. Each profile shows the satellite, its status and its HRIT frequency, with the
source and the date of each value. Choose the satellite your antenna points at (GOES-19 is GOES-East,
GOES-18 is GOES-West). A satellite that is not transmitting is marked; do not choose it without checking.
Details: [Satellite Manager](satellite-manager.md).

## 2. Set up the reception

Open **Configuration**, section **Reception** (the *Simple* mode, the default). Four steps, no typing of names or
numbers:

1. **Receiver.** The receivers the station detects now, with their state. Press **Refresh** after plugging yours in,
   then **Use this receiver**. A receiver whose driver is not built into the station is marked `Unsupported` and
   cannot be chosen; one that is in use by another reception is named and cannot be chosen either.
2. **Satellite.** The satellites the station can receive (GOES-16, GOES-18, GOES-19), each with its status. One
   that is not transmitting is marked; the station still lets you create the reception.
3. **Products folder.** Filled in with the current folder (`products` inside the data directory unless you changed it,
   see [below](#4-where-the-products-are)). Change it to use another disk.
4. **Summary.** What the station will set up: the plugin and pipeline, the name of the reception (for example
   `goes-19-rtlsdr`), the frequency of the satellite, the sample rate (the lowest the receiver supports that the
   decoder accepts), the gain (a starting value in the middle of the receiver's range, to adjust in the advanced mode),
   *start with the application*, and the folder. If the receiver is not configured yet it is added with those values;
   one that is configured keeps its settings. A receiver that cannot reach the decoder's minimum sample rate or
   bandwidth is refused here, with the numbers. The one switch, **Power the amplifier through the cable (Bias-T)**, is
   off: read the [Bias-T rules](sdr-configuration.md#bias-t-safety) before switching it on.

Press **Create the reception**. The station saves the settings and starts the reception by itself, connecting the
receiver if it is not connected: no restart. The list **Your receptions** shows its state live, with **Start**, **Stop**
and **Remove**. A reception edited in the advanced mode with non-default parameters, or fed by a playback file, is
marked *Configured in advanced mode* with a link to it. The Advanced mode (**Advanced mode** in **Configuration → General**)
gives the SDR and Pipelines editors, which show the same reception, editable.

### Advanced: the reception instance (JSON or editors)

A reception is a **pipeline instance**: the GOES HRIT pipeline, fed by one receiver, for one satellite.
The simple setup above writes it for you; to set every option yourself, use the *Pipelines* section of the advanced
mode ([creating-a-reception.md](creating-a-reception.md)) or `satwebreceiver.json`:

```json
"pipelines": {
  "instances": {
    "goes-east": {
      "plugin": "goes-hrit",
      "pipeline": "goes-hrit-reception",
      "source": { "device": "airspy:sn:0123456789ABCDEF" },
      "satellite": "goes-19",
      "autostart": true
    }
  }
}
```

| Option | Meaning |
|---|---|
| `plugin`, `pipeline` | Always `goes-hrit` and `goes-hrit-reception`. **Plugin Manager** lists them |
| `source` | `{ "device": "<identifier>" }` for a receiver (the identifier is shown in the device list and in the log), or `{ "file": "<name>" }` for a recording |
| `satellite` | The profile identifier chosen in step 1 (`goes-16`, `goes-18`, `goes-19`). It decides the frequency and the folder of the products |
| `autostart` | `true` starts the reception by itself when the application starts and the receiver is connected |

A saved instance applies at once, without restarting the application: it appears in the Pipeline Manager
and, with `autostart`, starts as soon as the receiver is connected. Reference:
[configuration](../operations/configuration.md#pipeline-instances).

## 3. Start and follow the reception

Open **Pipeline Manager**, select the instance and press **Start** (not needed with `autostart`). The
application checks the receiver, tunes it to the frequency of the satellite and starts the 14 stages.
Details of the screen: [Pipeline Manager](pipeline-manager.md).

| State | Meaning | What to do |
|---|---|---|
| `Running` | The signal is locked and frames are decoded | Nothing |
| `Warning`, lock lost | The pipeline runs but has no carrier, timing or frame lock | Check the antenna pointing, the amplifier power, the gain and the frequency. Right after the start this lasts a few seconds |
| `Warning`, data errors | Some frames cannot be corrected: the signal is weak | Improve the signal; reception continues with losses |
| `Warning`, input drops | The computer does not keep up with the sample rate | Run a release build (`./run.sh run --release`; a development build logs a warning at startup and cannot keep up on a Raspberry Pi). If the drops come back each time an image is delivered, raise `decodeQueueCapacity` in `processing.profileOverrides` (see below). Otherwise lower the sample rate (not below 1.854 MS/s) or close other programs |
| `Warning`, product sink refused | The disk is slow, full or failing: products wait, and reception pauses rather than lose them | Free space or fix the disk; the log (`Storage`) says what failed. Writing resumes by itself |
| `Unsupported` | The receiver cannot do it: sample rate below 1.854 MS/s, bandwidth below 1.2 MHz, or it cannot tune to the frequency | The reason is shown with the numbers. Change the receiver settings, then press **Start** again |
| `Error` | The start failed: receiver not connected, unknown satellite, device in use by another instance | Read the reason, fix it, press **Start** |

**Raspberry Pi 4.** Run a release build. Add the following to `processing` in the configuration file so
that the encoding of a large image does not hold the demodulator (about 11 s of buffer, a few MiB):

```json
"profileOverrides": { "decodeQueueCapacity": 1024 }
```

The board needs a power supply that keeps it out of under-voltage with the receiver and its amplifier
on the USB port (`vcgencmd get_throttled` shows `0x...5` while it lacks power): when the board lowers
its clock, the reception loses samples.

The **Dashboard** shows the satellite, the pipeline, the state and the counters: packets received and lost,
decoding errors, files reconstructed, last reception, and the estimates of the demodulator (marked as
estimates). "Images received" counts the images delivered, complete or not. A value with no source yet is "—"
([Dashboard](dashboard.md#processing)).

## 4. Where the products are

Under the products folder (the folder `products` inside the data directory, `data` by default, unless you choose
another, see below):

```
products/<satellite>/<year>/<month>/<day>/<type>/<name>
products/<satellite>/<year>/<month>/<day>/<type>/<name>.record
```

The day is the day **of the product** in UTC when it carries a time (an image's observation time), otherwise the day
of reception ([how files are stored](../operations/storage.md)). Each product has a `.record` file beside it: a text with one
`key=value` per line (type, size, completeness, originating file, time of reception, satellite) that later
versions use to index the products.

With the default **Keep only images** (see *What is stored* below), only the `image-*` folders appear; the
others are there when you choose their kinds in the Advanced mode.

| Folder (`<type>`) | Content |
|---|---|
| `emwin-text` | EMWIN text bulletins (`.TXT`), ready to read |
| `emwin-graphic` | EMWIN graphics (GIF, PNG, JPEG) |
| `emwin-unknown` | EMWIN files of another kind, and archives that could not be extracted, as received |
| `text-nws`, `text-gts`, `text-admin` | Text messages (NWS text products, GTS messages, administrative messages), **the original bytes** as received (`.raw`) |
| `text-rendition` | The same messages decoded to plain UTF-8 text (`.txt`), ready to read; invalid octets and control characters are replaced visibly and counted in the record |
| `unhandled-dcs`, `unhandled-other` | DCS files and files of other kinds: **stored as received**, with their header fields in the record. The messages of the DCS files are also decoded into the search database ([GOES DCS messages](#goes-dcs-messages)); the files of other kinds are never decoded |
| `image-abi` | Satellite images (GOES-19 and the GOES-18 images it relays): one PNG per channel, region and time, named like Goestools (`GOES19_FD_CH13_20261114T170020Z.png`), with the pixel values as transmitted (no contrast or color adjustment; enhancement comes in a later version). By default an image with missing parts is stored too, its gaps black, and its record says `status=incomplete` and lists the missing segments and lines; **Keep only complete images** (Configuration → Images) discards it instead, see *Images that did not arrive whole* below |
| `image-nws` | NWS charts, the GIF file as received |
| `lrit-image` | The original LRIT files of the images, **stored as received** (optional, see below) |

### Which satellites' images a GOES-19 station receives

The satellite you choose in step 1 is the one **your antenna points at**; the broadcast it transmits also **relays
the products of other satellites**. A station that receives GOES-19 (GOES-East) gets, in the same stream:

| Images of | Where in the broadcast | What the 40-minute reference recording of a GOES-19 station holds | How it is stored and listed |
|---|---|---|---|
| **GOES-19** | Virtual channels 1 (mesoscale), 2, 7, 8, 9, 13, 14, 15 (full disk) and 25 (Level 2+ products) | 23 images on channels 1 to 15, complete or incomplete (channel 25 is in a second, 10-minute recording) | `image-abi`, under GOES-19 |
| **GOES-18** (GOES-West), full disk, channel 13 at 4 km | Virtual channel 17 | **One** image (16 segments, 16:50 UTC), reconstructed complete | `image-abi`, under **GOES-18**, marked as relayed through GOES-19 |
| **Himawari-9** | Not in this broadcast: only **GOES-18** (GOES-West) relays it, on virtual channel 60 | None | `image-other`, under **HIMAWARI-9** (see below) |
| NWS charts (NHC maritime graphics) | Virtual channel 24 | 6 GIF files | `image-nws`, as received, under the satellite you receive |

The GOES-18 relay is **one image of channel 13 per hour**, not a share of the images: in the reference recording it is
1 of the 24 ABI images. A station does not receive most of its images from GOES-18.

Where a relayed image is kept and shown:

- **The file stays in the folder of the satellite you receive** (`products/goes-19/...`), because that is the reception
  that stored it. The satellite **of the image** is read from the image itself (the product code of the file, `GOES-18` for
  code 18), not from the reception, so **the gallery, the filters, the viewer, Latest Images and the animation list it
  under GOES-18** and the satellite filter offers *goes-18* next to *goes-19*.
- The card of the gallery says **Relayed via goes-19**, and the viewer has a line **Received through** with the
  satellite of the reception and the sentence that the image is of the other satellite. An image of the satellite you
  receive has no such line.
- Images stored before this behavior was introduced were listed under the satellite of the reception. **Rebuild the
  index** to list them correctly (`POST /api/v1/products/reindex`, [Image Gallery](image-gallery.md#if-the-list-is-empty-but-images-exist)); it
  only reads the files.
- The satellite choice of a [retention policy](retention.md) selects by the **folder** (the satellite you received), so a
  policy for *goes-19* also covers the GOES-18 images stored by that reception.
- **Himawari-9 needs a station that points at GOES-18.** GOES-19 does not transmit it, whatever the antenna or the
  settings. Its full disks are listed under *himawari-9*, with the band names of the Japanese agency (`VIS`, `IR1`,
  `IR3`), and have coordinates and map lines. This was built from public descriptions and tested with synthetic files:
  **no received Himawari-9 image has been checked yet**.
- If an image file of an origin the station does not know arrives, it is delivered like any LRIT image with the product
  type `image-other` and **no satellite is guessed for it**: its satellite is shown as *unknown*. A file that is not an
  image is stored as received (`unhandled-other`). This was checked with a synthetic file only.
- There is no separate satellite profile for a relay: a profile is a satellite your antenna can point at.

Rules you can rely on: a file is complete when it appears (it is written to a temporary area first); an existing
file is never overwritten (the same product received again is not stored twice, a different one with the same name is
stored as `name~1.ext`); stored files are read-only; nothing is deleted. Retention and cleaning do not exist yet. When
the free space of the disk falls below the minimum (**Configuration**, Storage, **Minimum free space**, 512 MiB by
default) new products are **not stored** (reception goes on and nothing is deleted); the state is visible at
`/api/v1/storage/status` ([storage](../operations/storage.md#disk-space-guard)).

**Choosing the folder of the products.** In **Configuration**, section Storage, **Products directory**
(`storage.productsDir`) takes a full path (for example a larger disk) or a folder name inside the data
directory; the default is `products`. Some system folders and the root of a disk are refused. The new folder
applies when a reception starts and no other is running; if you save it during a reception, that reception
keeps writing to the old folder until it is stopped. **Products already received are not moved**: they stay in the
previous folder, and you can move them yourself while no reception is running. The Dashboard shows the free space
of the disk of the folder that was in force when the application started.

**Images that did not arrive whole.** A reception can lose segments of an image (a weak signal, a dropout). By default the
station still stores that image, with the missing parts filled black, and says in its record that it is incomplete and which
segments and lines are missing. To store only whole images, turn on **Keep only complete images** in **Configuration**, section
Images: an image that closes with a part missing is discarded (nothing is written, listed or shown for it), counted on the
Dashboard as *Incomplete images discarded* and written to the log once, with its satellite, channel, region and how many
segments arrived. That is not a failure. In the Advanced mode, **Least share of segments received** lets you keep an image that
is nearly whole: with 85, an image with 14 of its 16 segments is kept and one with 13 is discarded; 100, the default, keeps whole
images only. The share counts the segments that really arrived, and an image whose segment count is not known is always treated
as incomplete. The switch applies the next time a reception starts and never deletes images already stored.

**What is stored.** By default the station keeps **only the satellite images** (switch **Keep only images**
in **Configuration**, section Storage, on). Weather texts, EMWIN charts, administrative messages, DCS files and
the original LRIT files are received and dropped as they arrive: nothing of them is written. One exception: while the
**search database** is on (the default), the weather bulletins (EMWIN text) and the DCS messages are still decoded and
their text goes to the database; only their raw files are dropped, so the products folder does not change. The Dashboard counts them as *Not stored (images only)*; that is not a failure. To keep some of them,
turn on the Advanced mode (Configuration → General), turn **Keep only images** off and check the kinds you want
in **Kinds to store**. A change applies the next time a reception starts; files already stored are never deleted
by the switch. **Upgrading from an earlier version:** a station that stored everything stores only the images
after its next reception start; turn the switch off to keep the previous behaviour. The old option
**GOES HRIT: store original files (compatibility)** of the section Plugins is read only by configuration files
that do not set the kinds.

## GOES DCS messages

The Data Collection System relays the readings of thousands of environmental platforms (river gauges, weather
stations, buoys). The GOES-R HRIT broadcast carries them in DCS files, and the station decodes every message: the
platform address, the time of the carrier, the signal strength, the frequency offset, the phase noise, the modulation,
the data rate, the channel, the spacecraft, the parity flag and the text the platform sent. Messages go to the **search
database** (table of DCS messages) through memory first and are written to the disk at the interval of the database
([text index](../modules/text-index.md)); there is no screen for them yet (task 379).

- **They are decoded whether or not the DCS files are stored**: with the search database on (the default), the DCS
  messages reach it even with **Keep only images** on; the raw DCS files are stored only if you turn **Keep only
  images** off and check **DCS files** (Advanced mode). With the search database off, the DCS files are dropped
  before they are decoded, as before. A change applies the next time a reception starts.
- **Platform filter** (Advanced mode, Storage): **Keep the DCS messages of every platform** is on by default. Turn it off
  and name a **DCS platform filter file**: a text file with one platform address (eight hexadecimal digits, any case) per
  line, `#` for comments. A relative path starts at the data directory. The file is read again when it changes. Messages
  of other platforms are counted as skipped and not stored; with the option off and no file, nothing is kept.
- **What the monitor shows** (System Monitor, processing metrics): DCS files, messages decoded, kept, skipped by the
  filter, missed messages (blocks the ground system reports as not received), block errors, files that are not of the
  decoded format (the old format that ended in 2019), the age of the last file and the platforms heard in the last 48
  hours with the most recent addresses. A dash means no DCS file was handled yet.
- The text is what the platform sent: ASCII text is readable; many platforms send *pseudo-binary* data that only the
  decoder of their own network turns into values; the station stores it as sent.
- **Verified:** the layout was checked on 312 real DCS files received by this project's own station (14 915 messages,
  every CRC correct). The files are not distributed with the software.

**Thanks.** The design of the DCS decoding, its filter file and the table of platforms heard follow the DCS handler of
[goestools](https://github.com/pietern/goestools) by **Pieter Noordhuis** (BSD-2-Clause) and its fork by **Carl Reinemann**
([creinemann/goestools](https://github.com/creinemann/goestools)), which follows the *HRIT DCS File Format* of Microcom
Design Inc. The code of SatWebReceiver is its own; the credit is also in
[THIRD-PARTY-NOTICES.md](../../THIRD-PARTY-NOTICES.md).

## Not available in this version

Image enhancement and color composites, a screen to see the images and read the messages and the list of received products in the interface, retention. The text messages are verified on synthetic files only: the reference recording holds none.
The screens say `Not Implemented` where they apply.

## Related

- [Pipeline Manager](pipeline-manager.md), [Satellite Manager](satellite-manager.md), [Plugin Manager](plugin-manager.md)
- [Dashboard](dashboard.md)
- Technical description: [swr-plugin-goes-hrit.md](../modules/swr-plugin-goes-hrit.md#plugin-and-pipeline)

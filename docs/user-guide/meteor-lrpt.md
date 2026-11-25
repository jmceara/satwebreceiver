# Meteor-M LRPT reception

The Russian polar satellites Meteor-M N2-3 and N2-4 send pictures of the Earth below them on 137.9 MHz
(LRPT, the MSU-MR imager). Unlike a geostationary satellite, a Meteor-M is above your horizon only a few
times a day, for about ten to fifteen minutes each time (a **pass**). The station can start the reception
before each pass, stop it after, and keep the channel images of the pass in the gallery.

> **Status.** Decoding is tested on a recording of an older satellite (Meteor-M N2, QPSK mode) made by
> someone else. **No live Meteor pass has been received by this software yet**, and the mode the two
> current satellites use (OQPSK) has never been checked on a real signal. Meteor-M N2-3 and N2-4 are **not
> declared compatible** ([compatibility](../operations/compatibility.md)). Expect to be among the first to try it.

## What you need

- **An antenna for 137 MHz, right-hand circular.** An omnidirectional one: a quadrifilar helix (QFH), a
  turnstile or a V-dipole, mounted outside with a clear view of the sky. The satellite moves across the
  sky, so the antenna is not pointed and no rotator is needed. A satellite dish (for GOES) does not serve.
- **A receiver that tunes 137 MHz**: the RTL-SDR Blog V3 and the Airspy Mini both do. Near FM broadcast
  stations a 137 MHz band-pass filter, and a low-noise amplifier at the antenna, usually help.
- **The station's location** (Antenna Alignment, *Station*): the passes depend on where you are.
- **Orbital elements** of the satellite, not older than the warning threshold (14 days by default): turn on
  the automatic refresh, or load them by hand, on the [Orbit page](antenna-alignment.md#orbit-page).

Meteor-M N2-3 is known to fade during a pass: its antenna did not deploy properly. N2-4 is the better
first target.

## Setting up the reception

1. Check that the receiver is configured ([SDR configuration](sdr-configuration.md)).
2. Create a reception ([Creating a reception](creating-a-reception.md)): plugin **Meteor-M LRPT**
   (`meteor-lrpt`), pipeline *Meteor-M LRPT reception* (`meteor-lrpt-reception`), your receiver as the source, and the satellite
   **Meteor-M N2-4** (or N2-3). The satellite gives the frequency and the transmission mode.
3. Switch on **Start and stop with the passes of the satellite** and keep the margins (60 seconds before
   the rise and after the set) or change them. Leave *Start with the application* off.
4. Save. The station predicts the passes of the next day and waits for the first one.

5. To check the pass afterwards (recommended for the first passes), switch on **Record the IQ of each pass**
   under the gate. The station records the raw samples of the receiver from the start to the stop of each pass
   (see [IQ recording](iq-recording.md#recording-a-pass-automatically) for the limits and the files). It needs a receiver as the source.

If nothing starts, open the [Logs](logs.md) (category *Pipeline*): a message starting with
`passgate.` says why — for example `passgate.elements_stale` (refresh the orbital elements) or
`passgate.station_not_registered` (register the station).

## During and after a pass

The reception starts before the satellite rises, runs during the pass and stops after it sets. You can
watch it in the [Pipeline Manager](pipeline-manager.md). The [Reception History](reception-history.md)
keeps each pass with its **predicted pass** (the maximum elevation and the predicted rise and set, an
estimate) and its products.

At the end of the pass the station stores **one grayscale image per channel** the satellite sent (today
channels 1, 2 and 4), 1 568 pixels wide, in the [Image Gallery](image-gallery.md), product type *MSU-MR channel
images*. The beginning and the end of a pass are always weaker: the parts that were not
received there are the edges of the pass, and the image stays **complete**. Parts lost in the middle of
the pass make the image **incomplete**. Either way the [Image Viewer](image-viewer.md) covers what was not
received; nothing is filled in.

The images are not placed on a map (no georeferencing yet), and their time is the time of the reception.

## Checking a pass afterwards

Open the reception in the [Reception History](reception-history.md) and press **Validation report**. It
downloads one JSON file with what the station knows of the pass: the versions, the receiver (driver and model
only), the predicted pass against the real start and stop, the **link quality summary** (how long the carrier
and the symbol timing were locked, the range of the carrier offset, frames valid, corrected, uncorrectable and
lost, packets, and the coverage of each channel), the products with their checksums, the IQ recordings that
cover the pass and the warnings of the log in that window. It holds no station location, serial number,
network address or credential; log lines are scrubbed. A part that is not available is `null` and listed in
`unavailable`; nothing is shown as zero. The error rate is an estimate and the packet loss may be off by whole
cycles of its counter. The stages do not measure a signal-to-noise ratio, so the report has none.

To have a pass judged by someone else, send the report together with the two files of the IQ recording of the
pass (`.sigmf-data` and `.sigmf-meta`). To replay it through the station:

1. Copy the two files into the `playback` folder of the data directory (or leave them in `recordings`).
2. Create a reception with the same plugin, pipeline and satellite as the pass, and as its source the file
   `file:sn:<name>` ([playing a recording back](iq-recording.md#playing-a-recording-back)); set `pacing` to `fast`.
3. Start it and compare its link summary (the same report) with the one of the live pass.

The frequency, the sample rate and the places where samples were lost come from the recording, so the result
is the one the live pass had.

## A colour picture of the pass

Open a channel image in [Image Enhancement](image-enhancement.md), choose *Composition*, and pick the
example **Meteor LRPT 2 / 2 / 1** (channel 2 as red and green, channel 1 as blue). The station finds the
other channels of the same pass. It is an example, not a calibrated product: it only shows where the two
channels differ, and only by day.

A channel that was received incomplete can still be used when the station knows which parts are
missing (the list says *incomplete: its missing parts stay marked in the result*). The colour picture is
then stored as **incomplete** and its missing parts are marked in the viewer like those of the channels.

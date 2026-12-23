# HimawariCast reception

HimawariCast is the broadcast of the Japan Meteorological Agency (JMA) for weather services: the full disk of
the Himawari satellite in up to 16 bands every ten minutes, with forecast and observation files. It needs no
registration. It is relayed by a communications satellite, **JCSAT-2B**, in C band.

> **Status.** **This software has never received the real signal.** The decoder was tested on signals made by
> the project itself and on files received by someone else in 2020. HimawariCast is **not declared compatible**
> ([compatibility](../operations/compatibility.md)). If you are in the coverage area, expect to be the first to try it.
> The file layer is the project's own reader. It is **not the official client** that JMA names (KenCast Fazzt
> Professional Client) and is not endorsed by JMA or KenCast.

## Can I receive it?

Only from East and South-East Asia, Oceania and the western and central Pacific. In the Americas, Europe and
Africa the satellite is below the horizon or its beam does not reach. From the Americas, the Himawari images
that GOES-18 relays ([GOES HRIT reception](goes-hrit-reception.md)) are the alternative.

## What you need

- **A dish of 1.8 to 2.4 m** pointed at **154° East** (JCSAT-2B, *not* Himawari), fixed. JMA recommends 2.4 m.
- **A C-band LNB**, linear, turned to **horizontal** polarization, with a stable (PLL) oscillator, usually of
  5 150 MHz. A 4 148 MHz band-pass filter helps where there is 4G or 5G nearby.
- **Power for the LNB, 13 to 18 V, from a separate power inserter that blocks DC towards the receiver.** The
  Bias-T of the receivers gives 4.5 V, which is not enough: leave it off. **DC from the inserter reaching the
  receiver can destroy it.**
- **An Airspy Mini at 6 MS/s or an Airspy R2 at 10 MS/s.** The signal is 3.1 MHz wide: the RTL-SDR and the
  Mini at 3 MS/s cannot take it in.
- **A computer with processing to spare.** The decoding was only measured on a desktop computer (Core i7); on a
  Raspberry Pi it was never tried.

## Setting up the reception

1. **Tell the station the frequency after the LNB.** No receiver tunes 4 148 MHz; the LNB brings it down to its
   oscillator minus 4 148 MHz: **1 002 MHz** for 5 150 MHz. In *Configuration → Satellites → Satellite frequency
   overrides* add the line `jcsat-2b/himawaricast=1002000000`
   ([Corrected frequencies](satellite-manager.md#corrected-frequencies)).
2. Configure the receiver ([SDR configuration](sdr-configuration.md)): 6 MS/s (Mini) or 10 MS/s (R2).
3. Create a reception ([Creating a reception](creating-a-reception.md)): plugin **HimawariCast**
   (`himawaricast`), pipeline *HimawariCast reception* (`himawaricast-reception`), your receiver as the source,
   and the satellite **JCSAT-2B (HimawariCast)**.
4. Save and start it. The first frames are used to lock.

If the reception does not lock, watch the [Spectrum](spectrum-waterfall.md): the signal is a flat hump 3.1 MHz
wide. The station looks for it up to 1 MHz away from the frequency set; when the oscillator of the LNB is further
off, correct the override by the difference, or raise `max_offset_hz` of the stage `demod`.

## What you get

The images appear in the [Image Gallery](image-gallery.md) under **Himawari-9**, the satellite that made them, one
per band every ten minutes. An image whose parts did not all arrive is stored as **incomplete**, with the
missing parts marked. An image is stored when all its parts are there; an incomplete one, when the observations of
the next half hour arrive or the reception stops. A stop waits five seconds: with a whole observation unfinished, some
of its incomplete images may not be stored.

Limits of this version:

- the visible band at full resolution (1 km) is stored as the ten files received, not as an image; the
  same view is stored as an image at 5 km;
- the viewer shows the numbers sent, not temperatures;
- forecast, observation and wind files are stored as received, not decoded.

Credit the **Japan Meteorological Agency** when you publish the images.

## Sending us a recording

A recording is what the project lacks most. With the receiver configured as above, record **at least one minute**
([IQ recording](iq-recording.md)) and offer the two files with the size of the dish, the LNB, the receiver and
your permission to use them in the tests of the project.

# Antenna Alignment

**Antenna Alignment** (menu *Reception*) collects the tools that help point a dish. Today the **Station**
and **Signal** pages exist. The tabs *Antenna*, *Pointing* and *Assistant* say **Not Implemented**: they are shown so
you can see what is coming, and nothing on them is simulated.

## Registering the station

The pointing calculations need to know where the station is. Open the **Station** tab and fill in:

| Field | What to write |
|---|---|
| Name | Optional, up to 64 characters. |
| Latitude and longitude | Decimal degrees (`-23.5`, `-46.6`) or degrees, minutes and seconds (`23°30'0"S`, `46°37'30"W`, or `23 30 0 S`). WGS84 (what a phone or a map reports). North and east are positive. |
| Altitude and what it is measured from | Optional. Meters, from -500 to 9000. Choose *Mean sea level* (a map, usually) or *WGS84 ellipsoid* (raw GNSS height). |
| Time zone | Optional. An IANA name such as `America/Sao_Paulo`. |
| Equipment notes | Optional, up to 500 characters. |

As you type a latitude and a longitude the page shows them again in degrees, minutes and seconds, so you can check
them against another source. Press **Save station** to store the record in the configuration of this station. A
wrong value is shown next to its field and nothing is saved; latitude and longitude have to be given together.

No station is registered until you save one. The station never invents a location: with none stored, the page says
so and the pointing tools will say they need it.

### Using the location of this device

**Use this device's location** asks the browser for its position **only when you press the button** (the browser
will ask your permission). The values go into the form and **nothing is saved** until you press *Save station*.
Check them before saving: a browser on a computer without GPS can be off by kilometers. If the browser refuses or
has no location service, the page says so.

### Removing the station

**Remove station** (after a confirmation) deletes the stored location. The pointing tools then have no location
until you register a station again.

## Watching the signal while you aim

Open the **Signal** tab, pick the receiver and the band to measure, and move the antenna in small steps. The page reads
the signal several times a second **only while it is open**; the exact rate depends on the computer and on the load, and the page says what it is.
The receiver must be connected and configured in the SDR Manager; the page says so when it is not, and shows nothing for a receiver that is not receiving.

- **Band.** Choose the downlink of the selected satellite profile, or type a center frequency in megahertz and a width in kilohertz, then press **Measure this band**.
  Without a band the estimate has nothing to measure and says so.
- **Spectrum estimate** (badge *Calculated estimate*). The large value is the signal-to-noise ratio of the band in decibels, with its level (none, weak, usable, good),
  the **trend** (rising, falling or steady, from the latest readings against the ones before), the **best value of this session** (with *Reset*) and the channel power.
  It is calculated from the spectrum the receiver sees: it is not a hardware measurement and not a promise that a decoder will lock.
- **Decoder** (badge *Estimate*). When a reception is decoding, the page shows whether the decoder is synchronized, its channel error rate and its input level.
  With no running reception it says there is nothing to show. A value that is not available is a dash, never zero.
- **History.** The chart shows the SNR of roughly the last minute.
- **Tone.** Off by default. Switch it on to hear the signal: a higher pitch is a stronger signal and silence means no value. Your browser plays it only after you switch it on,
  and it stops when you switch it off or leave the page.

## The alignment log

Below the readout, enter the **azimuth**, **elevation** and **skew** you set (any of them may be left blank), notes and, optionally, the satellite, and press **Record this reading**.
The station adds the readings it takes at that instant (the spectrum estimate and the decoder values, each labelled); you do not type them and they cannot be edited.
The list shows the newest first. Tick two entries to **compare** them: the table shows each value and the difference (the second minus the first); a value one of them did not have
is a dash and is not compared. **Delete** removes an entry after a confirmation. The log holds at most 1 000 entries; when it is full, delete one before recording another.
The log is kept by the station, in its database, and it is part of the backups; it does not hold your location.

## Your location is personal data

The location is stored only in the configuration file of this station. It is not written to the log above debug
level. Keep that in mind when you copy the configuration file to someone else.

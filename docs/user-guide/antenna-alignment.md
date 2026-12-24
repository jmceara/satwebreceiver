# Antenna Alignment

**Antenna Alignment** (menu *Reception*) collects the tools that help point a dish. It is in the menu in
both the Simple and the Advanced mode, with every page: **Station**, **Antenna**, **Satellite**, **Orbit**, **Pointing**, **Passes**,
**Phone**, **Signal** and the **Alignment assistant**. Each tab has its own web address (`/antenna-alignment/orbit`, the Station at
`/antenna-alignment`), so a bookmark opens it and the browser's *back* button returns to the tab you were on.

In the **Simple mode** the page has three tabs: *Station* (where you are), *Phone* (point the antenna) and *Signal* (fine adjustment). The other
tabs described here are listed in the Advanced mode; a link or a button that needs one still opens it.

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

## Registering the antenna

Open the **Antenna** tab and fill in what you know; every field is optional and nothing is assumed.

- **Antenna type** (parabolic dish, grid, patch or helix feed, other) and **Mount** (fixed, polar, azimuth and elevation).
- **Dish diameter**, or **width** and **height** for other shapes, in meters.
- **Feed** and **Polarization**. Linear is what GOES uses; right-hand circular (RHCP) is what NOAA APT and Meteor LRPT use.
- **Front end**: the elements after the antenna in signal order (LNA, filter, cable), each with a short description.
- **Notes**.

Press **Save antenna**. For a dish with a diameter the page shows the **beamwidth** at the frequency you type (it starts at
1694.1 MHz, GOES-R HRIT). It is an **estimate**, 70 × wavelength ÷ diameter in degrees: the real beamwidth depends on the feed,
the blockage and the dish surface, so confirm it on the Signal page. A bigger dish or a higher frequency means a narrower beam
and a finer alignment.

## Orbit page

The **Orbit** tab fetches and uploads the **orbital elements** (TLE or OMM) of the satellites the station knows: the built-in ones and the
ones you defined with a NORAD number in the *Satellite* tab. Elements describe where a satellite is; a geostationary satellite drifts a little
from its nominal longitude, and any other satellite can only be located from them. The pointing pages read what is stored. The elements of
each satellite are shown in its **Orbital elements** section on the *Satellite* tab ([below](#choosing-the-satellite)); the Orbit tab keeps
the elements stored for catalog numbers that no satellite of the station uses, until you delete them.

**Fetching from the network is off.** The station makes no outbound request until you turn on *Allow fetching orbital data from the network*.
The default source is CelesTrak (one request per satellite, `https://celestrak.org/NORAD/elements/gp.php?CATNR=<number>&FORMAT=json`); other
sources, the interval between refreshes (24 hours) and the age that raises a warning (7 days) are options of the configuration file
(`antenna.orbitalData`, [configuration.md](../operations/configuration.md#options)). When it is on, the station refreshes by itself and
*Refresh now* does it at once; the report shows each request, what was stored, what was ignored (a satellite the station does not track) and
what failed. A source that answers for an unknown number is an error of that request, not stored data. Nothing about your station, not even
its location, is sent. If this build has no HTTP client the page says *Unsupported*.

**Upload a file** works without the network: choose a TLE file (two lines per satellite, with or without a name line) or an OMM JSON file
(up to 60 KiB). Every entry is checked (line checksums, ranges, a date that makes sense); one bad entry does not hide the good ones, which
are stored, and the bad ones are listed with the reason. Elements of satellites the station does not track are read and ignored.

**Age.** Each set shows the **epoch** of its elements and their **age** counted from that epoch (not from the download), a *Fresh*
badge or a *Warning* when the age passes the threshold, where they came from (a source or *upload*) and the original text. A newer set
replaces the stored one, the same one only refreshes when it was fetched, and an older one never replaces a newer one.

**Position now** calculates the position with SGP4 (the sub-satellite latitude, longitude and height, and the Earth-fixed coordinates), always
with the epoch, the offset from it and the age flag. It is an **approximation**: it is as good as the elements are recent. Dating it more than
400 days from the epoch is refused.

The full-screen views are not part of the layout choice of the list screens ([layout-styles.md](layout-styles.md)); they are opened by the buttons described below.

## Pointing page

The **Pointing** tab shows the angles from your registered station to the satellite you selected on the *Satellite* tab (a menu lets you look at another one without
changing the selection). It needs the station (*Station* tab); without it the page says so and takes you there. It shows a **compass** (the true azimuth as a solid needle, the
magnetic azimuth as a dashed one, a legend naming each), an **elevation gauge** (0 at the horizon, 90 at the zenith, with your mask and the 10 degree low mark), a **skew indicator**,
large numbers with their units, where the position comes from and the **age** of the orbital elements, and the warnings: not visible, below your mask, low elevation, old orbital data.
If you registered a dish diameter on the *Antenna* tab, a **band** on the compass and the gauge shows the beamwidth estimate (half-power, an estimate, from the first frequency
of the satellite's profile): inside it the satellite is within the beam. *Refresh* reads the values again; *Update every 10 seconds* is off by default.
*Summary* opens a card with everything and the sources and ages, to **print** or **copy as text** (nothing leaves your computer); your location is never in it.

The same values are served by `GET /api/v1/antenna/pointing`. For the registered station and a satellite it gives the **true azimuth** (from true north, clockwise), the **magnetic azimuth** (what a compass reads, from the
declination you entered or, without one, from the magnetic model of the station), the **elevation**, the **distance**, whether the satellite is **visible** (above the horizon and above your elevation mask, with a warning below
10 degrees) and, for a geostationary satellite with a linear polarization, the **skew** of the feed. Every value says where the position comes from: the nominal longitude of a geostationary
satellite, or the orbital elements stored on the *Orbit* page, with their age.

Three options of `antenna.pointing` in the configuration file tune it: `magneticDeclinationDeg` (east positive, with `magneticDeclinationSource`, the place you read it from; it wins
over the **magnetic model** of the station, the World Magnetic Model of NOAA/NCEI that the station downloads when you press *Update the magnetic model now* in the calibration of the *Phone* tab, and with
which it calculates the declination of its own position and date), `elevationMaskDeg` (0 to 60 degrees, default 0) and `refraction` (default `false`: when `true` the
elevation includes the bending of the signal by the atmosphere, an approximation for standard weather). The skew is positive counter-clockwise seen from behind the dish looking at the satellite.
No obstruction (trees, buildings) is modelled.

## Passes page

The **Passes** tab lists when the satellites that are not geostationary (NOAA, Meteor and the operator satellites with orbital elements) pass over
your station in the next 48 hours: the **rise** time (in the local time of your browser), the **highest elevation**, the **duration**, the
azimuths of rise and set and the direction (northbound or southbound). A **countdown** says when the next one rises, or when the one passing now
sets. *Show* draws the **sky path** of a pass on a round plot (the centre is straight overhead, the edge the horizon, north up), with the rise,
the highest point, the set and your horizon mask. Everything there is an **estimate** from the orbital elements stored on the *Orbit* tab, and
each satellite says how old its elements are; old ones are marked *Warning*. Geostationary satellites have no passes: they are shown as always or
never in view. You can pick one satellite, type a minimum elevation for this view, and a frequency to see the expected **Doppler shift**
(nothing is tuned).

In the configuration file, `antenna.pointing` takes `passWindowHours` (1 to 168, default 48), `passMinElevationDeg` (0 to 60, default your
elevation mask) and `horizonMask`, a list of up to 36 points `{ "azimuthDeg": 120, "elevationDeg": 15 }` giving the height of trees and
buildings around you, joined by straight lines: a pass must clear them. The same data is served by `GET /api/v1/antenna/passes`.

## Choosing the satellite

Open the **Satellite** tab. It lists the built-in satellites with the data that was checked against a technical source (longitude,
NORAD catalog number, status), each with the source and the date of the check, and the satellites you define yourself. The list is drawn in
the [layout of list screens](layout-styles.md) you chose, like the receivers or the plugins: each satellite has its own address,
`/antenna-alignment/satellite/<satellite>`, and the sections **Overview**, **Orbital elements** and, for one you defined, **Settings**. Its
state is *Stopped* when its verified status is not *transmitting*, *Warning* when its orbital elements are older than the warning age, and
*Error* when the stored elements cannot be used. The line above the list says which satellite is selected.

- Press **Point at this satellite** to choose it; the choice is kept and the satellite is tagged *Target*. A satellite that is not transmitting is chosen only with a warning that says so.
- With the station registered, each geostationary satellite shows whether it is **above the horizon** and its approximate elevation. A satellite **below the horizon** is flagged and cannot be received
  from your station. The value is approximate (spherical Earth, station altitude ignored); the pointing angles come with the pointing calculations. Without a station, or for an orbit that needs orbital
  elements, the page says it cannot tell and shows nothing instead.
- **Define a satellite for pointing** adds your own in a dialog (identifier, name, and either a longitude for a geostationary satellite or a NORAD number for another orbit, plus notes). These are marked
  *Defined by you, pointing only*: there is no reception plugin for them, so they can be pointed at but not received. A built-in identifier cannot be reused, and at most 16 can be defined.
- **Edit** opens the satellite's **Settings** section: change the name, the orbit, the longitude or the NORAD number and the notes, then *Save* (the identifier stays). **Remove** asks first; removing the
  selected satellite leaves none selected, and its stored orbital elements are kept on the *Orbit* tab.
- **Orbital elements** shows the elements stored for the satellite's NORAD number: epoch, age with its *Fresh* badge or *Warning*, source, format, the values and the original text. **Position now**
  calculates its approximate position (now, or at a UTC time you type), as on the Orbit tab. **Delete the elements** asks first. A satellite with no NORAD number has no elements; fetch or upload them on the
  *Orbit* tab.

## Watching the signal while you aim

Open the **Signal** tab, pick the receiver and the band to measure, and move the antenna in small steps. The page reads
the signal several times a second **only while it is open**; the exact rate depends on the computer and on the load, and the page says what it is.
The receiver must be connected and configured in the SDR Manager; the page says so when it is not, and shows nothing for a receiver that is not receiving.

- **Band.** While a reception is running on the receiver, the page measures the downlink of its satellite by itself (the frequency in effect and a width of 100 kHz) and there is nothing to choose. When none is running, choose the downlink of any satellite profile, or type a center frequency in megahertz and a width in kilohertz, then press **Measure this band**.
  Without a band the estimate has nothing to measure and says why (a *Stopped* state, with the reason).
- **Spectrum estimate** (badge *Calculated estimate*). The large value is the signal-to-noise ratio of the band in decibels, with its level (none, weak, usable, good),
  the **trend** (rising, falling or steady, from the latest readings against the ones before), the **best value of this session** (with *Reset*) and the channel power.
  It is calculated from the spectrum the receiver sees: it is not a hardware measurement and not a promise that a decoder will lock.
- **Decoder** (badge *Estimate*). When a reception is decoding, the page shows whether the decoder is synchronized, its channel error rate and its input level.
  With no running reception it says there is nothing to show. A value that is not available is a dash, never zero.
- **History.** The chart shows the SNR of roughly the last minute.
- **Tone.** Off by default. Switch it on to hear the signal: a higher pitch is a stronger signal and silence means no value. Your browser plays it only after you switch it on,
  and it stops when you switch it off or leave the page.

## Phone coarse alignment

Open the **Phone** tab on the phone you will rest on the antenna. It is for the first, rough aiming; the fine adjustment is made by the signal ([Field mode](#field-mode-aiming-with-a-phone)).
Everything on it works over **HTTPS**: browsers give the location and the sensors only to a secure page, and say so when they refuse.

1. **Location.** *Detect my location* asks the phone for its position and shows it with the accuracy the phone reports. **Nothing is saved or used until you press *Use as my station***; *Discard*
   forgets it. When the phone cannot (permission refused, no GPS, too slow, no HTTPS) the page says which and offers the Station tab to type it. No location is ever assumed.
2. **Satellite and angles.** Choose the satellite. The page shows the **magnetic azimuth** to point at (what a compass reads), the true azimuth and the elevation, each an estimate, with the declination used and where it
   comes from. Without a declination in the configuration there is no magnetic azimuth: type one in the calibration (kept in this browser only).
3. **Orbital data.** The age of the orbital elements the angles use, with a warning when they are old. A satellite with no elements is aimed at the nominal longitude of its profile, and the page says so.
   *Update orbital data* fetches fresh elements, **only when you enabled the network on the Orbit tab**; otherwise it says so and *Upload a file* opens the Orbit tab.
4. **Sensors.** The screen follows the drawing of the approved mockup, in the colours of the theme you chose, from the top: the satellite, the **compass**, the **target azimuth** in large figures, the **elevation gauge**, and the **target elevation** beside the
   **current tilt**. Press *Start sensors* (some phones ask for permission then; the state of the sensors is written beside a standard state badge). The compass has two needles: the fixed pointer at the top is where the
   phone points now (the dial turns so the heading is always there), and the green needle on the dial is the target azimuth, with its tolerance band and an arc from the heading to the target; the gauge has the thick needle of
   the tilt and the dashed line of the target elevation. A
   plain instruction says *Turn right 12°*, *Turn left* or *ON TARGET*; the tilt gauge says *Raise* or *Lower* the same way. The tolerance is half the beamwidth estimate of your dish; without a dish
   diameter it is ±3°, and the page says so. A phone that gives no heading (a relative sensor) shows the tilt only and says why; a browser with no sensor shows the target angles only.
   *Calibrate phone* and *Check my location* move to the calibration and the location cards below; *Go to signal* opens the Signal tab.
   **Full screen** (the green button above them) opens the same guidance as an app: a dark screen with no menu, with *Point* selected in the *1 · Point / 2 · Signal* control. At the top it has one large
   instruction (*Turn right 23°*, then *Raise 6°*, then *ON TARGET*) with the other axis on the line below, amber while the phone is outside the tolerance and green when both axes are inside it, then the compass dial with the
   target on its ring, and a tilt level from the horizon to the zenith with the tolerance band, the current tilt and the target. *Start sensors* starts the sensors as on the tab. The compass icon in the top bar
   opens the calibration over the screen. The back gesture of the phone or the X leaves it. Browsers that have the Fullscreen API also hide their own bars; iPhone Safari does not have it, and the view then
   covers the page without hiding the browser bar. The values are estimates, as on the tab. Without a usable station position there is no target: the page says so in a
   *Stopped* state and the dials show nothing to point at; a browser with no sensor shows the target and the state *Unsupported*.
5. **Calibration** (kept in this browser, never sent to the server; *Reset the calibration* clears it):
   - *Compass:* draw a figure 8 in the air. The phone's own accuracy is shown when the platform reports it (iOS does, Android does not: then the page says it gives none).
   - *Declination:* the station calculates it with its magnetic model (the World Magnetic Model of NOAA/NCEI). The card says which model is kept and until when it is valid; *Update the magnetic model now*
     downloads the current one from NOAA (needs `satellites.manage`; nothing about the station is sent; [ADR-033](../architecture/decisions/ADR-033-world-magnetic-model.md)). A declination in the
     configuration wins; without a model or a configured one you can type it here, for this browser only.
   - *Mounting:* lay the phone on the antenna with one edge along the boresight and pick that edge: a drawing shows the dish from the side with the phone on its feed arm, and the phone from above with the
     chosen edge pointing to the satellite. Then put the phone on a level surface and press *Zero the tilt here*.

**Limits.** The metal of a dish, a tripod or a mast disturbs the magnetic sensor and the heading can be wrong by many degrees near it; the readings are an aid, not a measurement. The screen is
kept on while the page is open, if the browser allows it. This page, and its full-screen view, have not been checked on a real phone yet: see the task log.

## Alignment assistant

The **Assistant** tab walks you through the eight steps of aligning an antenna, using the pages you already know. Your place is kept **by the station**: close the browser, or continue on
another phone, and the assistant resumes at the same step with the same satellite. There is one session at a time. An account that can only look can move through the steps but its place is not
kept, and it cannot record or finish.

1. **Select the satellite.** The satellite is kept with your place; the target saved on the *Satellite* tab does not change.
2. **Confirm the location.** The assistant checks that a station location is registered (on the Station tab, or detected with the phone). It never shows or assumes the location.
3. **Calculate the pointing.** The angles are calculated and the **checks** say whether they can be used: the station is registered, the satellite is **visible** (a satellite below the horizon or the
   elevation mask blocks the step), and the **orbital data** are fresh (old elements are a warning, no elements is blocking, and the nominal longitude of a geostationary profile is a note).
4. **View the angles.** On a computer the Pointing page appears in the step. On a phone the step opens the **Phone** page.
5. **Monitor the signal.** The receiver checks say whether the receiver is **open and tuned** (a frequency applied, a pipeline decoding with it, or a band selected on its spectrum) and show the
   **Bias-T** state with its safety note: the Bias-T sends DC power up the cable, so never switch it on with a cable or device that cannot take it. The assistant only **reads** the Bias-T and never
   changes it. On a computer the Signal page appears in the step; on a phone the step opens the **field mode**.
6. **Record the changes.** The alignment log appears with the satellite filled in, and above it the reading a position recorded now would carry (the page keeps the spectrum of the receiver measuring, as the Signal page does). Without a measured band or a running decoder a position has **no reading**, so it has no quality and cannot be the best: select a band in step 5 first. Record each position that looks good.
7. **Compare the results.** A table of the positions recorded since the assistant started, for the chosen satellite, newest first. Each has a **quality**: the decoder figure when the entry has one,
   otherwise the SNR estimate of the spectrum, on the scale of the field mode. It is an indicator to compare positions, not a calibrated measurement; an entry with no reading has no quality and is
   never the best.
8. **The best alignment.** The position with the highest quality (the most recent of equal ones), with its notes. *Save the summary and finish* adds one entry to the alignment log (the best
   angles, with the text starting `[assistant]`) and ends the session; the readings that entry carries are those taken when you save it, not at the best position. Summaries are not counted as
   recorded positions the next time. With nothing to rank, *Finish without a summary* ends it.

After finishing you can **review the steps** or **start a new alignment**.

## Field mode: aiming with a phone

Press **Field mode** on the Signal tab when you hold the phone in one hand and turn the antenna with the other. It opens a full-screen view like an app: dark, with no
menu, the screen kept on, and the browser's own bars hidden where the browser allows it (iPhone Safari does not). The top bar has the **X** that leaves, the satellite that the
running reception is receiving (when there is one) and the receiver, and an **options** button. The **1 · Point / 2 · Signal** control switches to the compass and tilt guidance of the
[Phone page](#phone-coarse-alignment) and back; the back gesture of the phone or the X returns to the full Signal tab.

The reading is the largest thing on the screen, and the gain and **Record position** stay at the bottom while the rest scrolls. **Options** opens a sheet from the bottom
with the tone, the vibration, the AGC and Bias-T switches (and the stage the gain buttons move), the colour thresholds and a **Full page** button.

- **Signal quality.** A large percentage with a word (weak, fair, good, excellent) inside an arc gauge, with a mark at each threshold and a dot at the best value of this visit. It is an **indicator** to compare positions, not a calibrated
  measurement, and the line below says what it was scored from:
  - when a reception is decoding, the **decoder**: its channel error rate, expressed as the Viterbi corrections per frame that Goestools shows. 100 % is 100
    corrections or fewer, 0 % is 2 000 or more; a decoder that is not synchronized stays below *fair*;
  - otherwise the **spectrum estimate**: the SNR of the band you selected on the full page, 0 % at 0 dB, 100 % at 15 dB;
  - with neither, no score is shown.
  The words start at 35 % (fair), 65 % (good) and 90 % (excellent). Change them under **Colour thresholds** in the options; the marks move with them, and they are kept in this browser.
- **Viterbi per frame (goal below 500).** The number Goestools users know, from the decoder's error rate. Below 500 is a good lock. A dash when no decoder runs.
- **SNR.** The spectrum estimate in dB. **Trend** and **Best** follow the score of this visit. Under them a line shows the quality over the **last minute**: one reading a second, kept only while the view is open and never stored.
- **Record position** adds an entry to the alignment log with the readings and the gain the station reads at that moment.
- **Tone** and **Vibrate when the quality improves**, in the options, are off until you switch them on. The view asks the browser to keep the screen on and says whether it could.

### Changing the gain while receiving

The **−** and **+** buttons change the gain of the running receiver by the receiver's own step, within its own **minimum and maximum**, which are shown with the
current value. Hold a button to repeat. The value shown is the one the receiver reports after the change. At a limit the button is shown dashed and the page says so.
For a receiver whose gain is set by stage you choose the stage in the options; a preset moves its index.

**While a reception decodes.** When a pipeline is receiving with the receiver, the gain still changes live: the page says *Applies to the running reception of …*,
the reception keeps running on the same frequency, and the decoder figures (Viterbi, quality) show the effect. Each change is recorded with the reception and listed on
the [Reception Quality](reception-quality.md#receiver-setting-changes) screen. The frequency, the sample rate and the bandwidth of the receiver stay as the pipeline needs
them; change those in the SDR Manager after stopping the pipeline.

The buttons are **locked**, with the reason, when the receiver is not open, was never configured, its automatic gain control is on (switch the AGC off below), or
its driver does not accept a gain change while receiving (stop the stream in the SDR Manager and change it there).

### AGC and Bias-T

In the options sheet, two switches, shown only for what the receiver has (otherwise *Unsupported*):

- **Automatic gain control (AGC).** On, the receiver sets its own gain and the gain buttons are locked. Like the gain, the AGC you try is put back when you leave the
  field mode, unless you press **Keep this gain**.
- **Bias-T (power to the antenna LNA).** Feeds DC power to the LNA through the antenna cable. Switching it on asks for a confirmation and shows the limits the receiver
  declares (voltage, current, port). Switching it off cuts the LNA, and the signal with it. The page **never switches the Bias-T on its own**: it stays as you leave it,
  also when you leave the page.

Both work while a reception decodes, like the gain, when the receiver's driver accepts the change while receiving; otherwise the switch is locked with the reason.
The same controls are on the full Signal tab, in the *Receiver gain, AGC and Bias-T* card.

**Restore previous** goes back to the gain before your last change. A gain you try is put back to the one the receiver had when you opened the field mode when you leave it,
unless you press **Keep this gain**. The station saves every gain it applies, so if the page cannot send the old one back (you close the browser or the connection drops),
the tried gain stays; set it again in the SDR Manager.

## The alignment log

Below the readout, enter the **azimuth**, **elevation** and **skew** you set (any of them may be left blank), notes and, optionally, the satellite, and press **Record this reading**.
The station adds the readings it takes at that instant (the spectrum estimate and the decoder values, each labelled) and the gain the receiver applied; you do not type them and they cannot be edited.
The list shows the newest first. Tick two entries to **compare** them: the table shows each value and the difference (the second minus the first); a value one of them did not have
is a dash and is not compared. **Delete** removes an entry after a confirmation. The log holds at most 1 000 entries; when it is full, delete one before recording another.
The log is kept by the station, in its database, and it is part of the backups; it does not hold your location.

## Your location is personal data

The location is stored only in the configuration file of this station. It is not written to the log above debug
level. Keep that in mind when you copy the configuration file to someone else.

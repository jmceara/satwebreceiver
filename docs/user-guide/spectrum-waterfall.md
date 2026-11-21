# Spectrum Analyzer

The **Spectrum Analyzer** (menu *Reception*) draws the spectrum of the signal a receiver is getting, live: the
strength of the signal (vertical axis, in dBFS) at each frequency (horizontal axis, in MHz). Use it to see whether
the receiver hears anything, to tune to a signal and to check that the gain is not too high. The waterfall, the
history of the spectrum, is below the plot (see [The waterfall](#the-waterfall)).

If a receiver is **simulated**, the screen says *Simulated: demonstration data* above the plot. A simulated
receiver is for trying the station without hardware; its signals are not real.

## Getting a spectrum

1. Open **Spectrum Analyzer**. The **Receiver** list holds the receivers the station detected. If there are none,
   plug one in (or switch on the simulated receiver in [Configuration](configuration.md)) and open the page again.
2. If the receiver is not connected, press **Connect**. The station opens it and keeps it until you disconnect it
   or stop the station.
3. A receiver that was never configured asks for a **first configuration**: choose the center frequency and press
   **Start**. The station picks the sample rate closest to 2.4 MS/s that the receiver supports and a modest gain.
   Change the gain afterwards in the **Gain** card (see below).
4. The plot appears and moves. **State** says *Live* while frames arrive.

A receiver that a **pipeline** is using (for example a running reception) shows its spectrum too, but its
frequency cannot be changed here: stop the pipeline first.

## Reading the plot

- **Horizontal axis.** The frequency in MHz. The plot always shows the whole band the receiver captures: the
  **center frequency** plus and minus half of the **span** (the sample rate). The dashed line is the center.
- **Vertical axis.** The level in dBFS, decibels below the strongest signal the receiver can represent (0 is full
  scale). A flat, noisy floor is the receiver's noise; a narrow peak is a signal.
- **Readout.** *State*, *Center*, *Span*, *Frame rate* (how many frames per second this screen receives) and
  *Peak level* (the strongest point of the last frame).

## Controls

| Control | What it does |
|---|---|
| **Center frequency**, **Tune** | Retunes the receiver. The unit (MHz or kHz) is chosen next to the field. A frequency the receiver cannot reach is refused before sending. |
| **FFT size** | The number of points of the analysis. More points separate close signals; fewer give a faster, smoother trace. The sizes offered are the ones this computer allows. |
| **FFT window** | The window applied before the analysis. *hann* is a good general choice. |
| **Update rate** | The most frames per second the station computes. |
| **Reference level** and **Range** | The level at the top of the plot and how many decibels it covers. They change only how this screen draws. |
| **Pause** / **Resume** | Freezes the plot on the last frame and stops the station from sending frames to this screen. Resume asks for fresh ones. |

The FFT size, window and update rate belong to the receiver: they apply to every screen that shows its spectrum
and are kept until the station restarts. The center frequency belongs to the receiver too, so a change of it is a
change for everything that uses the receiver. Pausing and the reference level and range affect only this screen.

A hidden browser tab stops receiving frames by itself and starts again when you come back to it.

## Peak hold

Turn on **Show peak hold** under the spectrum to draw a thin line at the highest level each frequency has reached.
It reveals signals that come and go (a satellite passing, bursts) and helps pointing an antenna: move it and watch
the line rise. **Reset** clears it, and it restarts by itself when the center frequency or the span changes. With a
**Decay** of a few dB per second the line falls back, so it follows slower changes. The table lists the five
strongest peaks of the held line with frequency and level; a peak must stand at least 10 dB above the noise floor
(estimated as the median of the spectrum) and be at least 2 % of the span from a stronger one. The levels are
relative to full scale (dBFS) and the list is computed in the browser from the frames it receives.

## Signal quality

The **Signal quality** card measures one band of the spectrum so you can tune the gain and point the antenna
before a decoder is involved. Choose the band: **Between markers A and B** (place both markers first),
**Around** the downlink of the selected satellite profile (the profile gives the frequency, you choose the width,
100 kHz at first) or **Around a frequency I type**. Then press **Measure this band**; **Stop measuring** ends it.
The band is remembered by the receiver until the application restarts.

The card shows the **indicator** (no signal, weak, usable, good), the **SNR** in decibels, the **channel power**
and the **noise in the band** in dBFS, the **noise density** in dBFS per hertz and the **occupied bandwidth**
(the width that holds 99 % of the signal), and the band actually measured (the one you chose, cut to the span and
to whole FFT bins). The SNR is the signal power over the noise power in the width of the band, so a wider band
reads a lower SNR for the same signal. The indicator is weak from 3 dB, usable from 8 dB and good from 15 dB.

These numbers are **calculated estimates from the spectrum**. They are not measurements from the receiver
hardware, and they do not say whether a decoder will lock; use them to compare adjustments. Turn on averaging
to steady them. A band wider than most of the span leaves little noise to compare with and reads too low; the
occupied bandwidth is shown only from 3 dB of SNR.

## Constellation

The **Constellation** card shows the symbols of a running GOES HRIT pipeline as the demodulator sees them,
just before they become soft bits, refreshed about five times per second. It needs no receiver selection: it
follows the pipeline that runs. With no pipeline running it says **No pipeline running** and draws nothing.
It pauses while the page is hidden.

Each dot is one symbol; the two circles on the horizontal axis mark the ideal points at ±1 (the symbols are
scaled so that their average distance from the vertical axis is 1). Each new set of dots is drawn over the
previous ones, which fade, so you see a short history. How to read it:

- **Two tight clusters** around the circles: the carrier and the timing are locked and the signal is clean.
- **Two wide clouds** that touch in the middle: locked, but the signal is weak or noisy. A weak but decodable
  GOES signal looks like this.
- **A ring** (dots spread around a circle): the carrier is not locked; the symbols rotate.
- **One round cloud** in the middle: noise, no signal.

The badge says **Locked** or **Not locked**. **MER** (modulation error ratio) is calculated from each set of
dots while locked: how far the dots are from the ideal points, in decibels; higher is better. It is calculated,
not measured by the hardware, and it is also recorded with the other measurements. Without lock it shows —.

## Averaging

The **Averaging** card makes the receiver average the power of successive spectra before the trace is drawn, which
smooths the noise so weak signals and the noise floor stand out. **Block of spectra** publishes the mean of 2 to 256
spectra as one frame (the update rate falls by the same factor); **Exponential** follows the signal continuously and
the **Time constant** says how long it takes to follow a change (about 63 % of a step after one time constant).
Averaging works on power, not on decibels, and at the full FFT resolution, and it restarts when the FFT, the
center frequency or the span changes. The trace and the waterfall show the averaged spectrum and a badge says which
averaging is in force.

The card also shows the **noise floor estimate** the receiver publishes with each frame: the median level of all
the bins, so a few signals do not raise it. It is an estimate in dBFS: for noise alone and no averaging it reads
about 1.6 dB under the mean noise power, and the difference fades as more spectra are averaged.

## Markers

Click the plot, or the waterfall, to place **marker A**; the next click places **B**. With both placed, a click moves
the nearer one. A marker snaps to the nearest frequency bin of the latest frame. Drag a marker by its letter, or
focus it with the keyboard and use the left and right arrows (Shift moves ten bins) and Delete to remove it;
**Place marker at center** does the same without a pointer. The markers appear on both views at the same
frequency and are remembered in this browser only.

The **Markers** card gives each marker's frequency and level (the level of the latest frame at that frequency, or
*Outside the span*) and, with both placed, the **delta** from A to B in kHz and dB. For each marker, the buttons
**previous peak**, **peak** (the strongest) and **next peak** jump to a peak at least 10 dB above the noise floor
estimate, the same rule as the peak table. When a satellite profile is selected, its expected downlink frequency
appears as a fixed, named dotted marker; without a profile there is none.

## Gain

The **Gain** card sets the gain of the receiver while you watch the spectrum. Its controls come from what the
receiver reports it supports: one overall gain, one control per stage (in decibels or as a position), or a preset,
and an **Automatic gain control** switch. A control the receiver does not have is not shown, and a receiver without
gain control says so. A change is sent a moment after you stop moving the control, so dragging a slider is one
command; the values shown are the ones the receiver reports as applied, and the spectrum shows the effect at once.
Turning the AGC on makes the receiver adjust the gain itself, so the manual gain may have no effect. Choosing
another way of setting the gain applies the lowest values of that way.

The controls are disabled, with the reason shown, while a pipeline is using the receiver (stop the pipeline to
change the gain) and on a receiver that does not accept gain changes while it streams. When the receiver or the
station refuses a change, the card says so and keeps the values in force. When the spectrum is close to full scale
the card also suggests lowering the gain.

## Possible overload

When the strongest point of the spectrum reaches **-3 dBFS** or more, the screen shows **Close to full scale** and
a *Possible overload* notice. A receiver that is overloaded produces false signals (ghost peaks and a raised
floor) and the picture decoded from it is worse. Lower the gain until the warning goes away and the peaks stay
well below it. This is an **estimate** made from the spectrum: the receiver does not report its overload, so a
strong signal that is really there can raise the warning without any overload, and a broadband overload can be
missed.

## The waterfall

Below the plot, the **Waterfall** shows the history of the spectrum. Each row is one moment, **the newest at the top**;
older rows move down. The horizontal axis is the same frequency scale as the plot above (when the zoom is 1x the two
line up) and the labels on the left are the **clock times** of the rows. The color of a point is its level: the
weakest levels have the first color of the map and the strongest the last. A steady signal is a vertical line; a
signal that comes and goes is a dashed line; a signal that drifts is a slanted line.

| Control | What it does |
|---|---|
| **Color map** | Classic (blue to red), Viridis, Heat or Grayscale. |
| **Lowest level** and **Highest level** | The levels at the first and the last color. Raise the lowest level until the noise floor turns dark, and lower the highest level until weak signals show. The highest is always at least 10 dB above the lowest. |
| **Frequency zoom** and **Zoom position** | Enlarge part of the band (2x, 4x or 8x) and move it with the position slider. It enlarges the rows already received: it does not ask the receiver for more detail, and the plot above keeps the whole band. |
| **Time zoom** | Show the whole history or only the newest 100, 50 or 25 rows, stretched to fill the picture. |
| **Rows per second** | How often a row is added. It cannot be more than the *Update rate* of the spectrum. A lower rate shows a longer time in the same picture. |
| **History kept** | How many rows are kept (100 to 1000). The oldest are discarded. Lowering it discards rows at once. |
| **Clear history** | Empties the waterfall. |

**Pause** freezes both the plot and the waterfall and **keeps the history**; **Resume** continues the waterfall
with new rows at the top, next to the last row before the pause (nothing is made up for the time that passed; the clock times show the gap). Retuning the receiver does not clear
the waterfall: rows received at another center stay at their own frequencies. The waterfall is drawn on this
screen only; it is not recorded to a file. The old Waterfall address opens this same screen (there is no separate menu entry).

## When something is wrong

| What you see | Meaning |
|---|---|
| *Connection lost* | The connection to the station was lost. The plot resumes by itself when it is back. |
| *The spectrum could not be started* | The station refused the subscription; the reason is written below it (for example, the receiver is not connected). |
| *The receiver was not tuned* | The receiver refused the frequency, or a pipeline is using it. The reason is written below it. |
| *No receiver detected* | The station found no receiver. Check the cable and the driver as described in [SDR device configuration](sdr-configuration.md). |

Not verified yet: the screen has been exercised on the simulated receiver only; its behavior with a physical
receiver is recorded separately when it is tested.

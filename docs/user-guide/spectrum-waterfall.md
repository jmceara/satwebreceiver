# Spectrum Analyzer

The **Spectrum Analyzer** (menu *Reception*) draws the spectrum of the signal a receiver is getting, live: the
strength of the signal (vertical axis, in dBFS) at each frequency (horizontal axis, in MHz). Use it to see whether
the receiver hears anything, to tune to a signal and to check that the gain is not too high. It is drawn like the
spectrum of a desktop SDR receiver: one dark panel with the smoothed trace on top and the waterfall, the history of
the spectrum, right under it (see [The waterfall](#the-waterfall)). The options are in two dialogs, **Display** and
**Receiver**, so the page below the plots holds only the measurements (markers, signal quality, constellation).

If a receiver is **simulated**, the screen says *Simulated: demonstration data* above the plot. A simulated
receiver is for trying the station without hardware; its signals are not real.

## Getting a spectrum

1. Open **Spectrum Analyzer**. The **Receiver** list holds the receivers the station detected. If there are none,
   plug one in (or switch on the simulated receiver in [Configuration](configuration.md)) and open the page again.
2. If the receiver is not connected, press **Connect**. The station opens it and keeps it until you disconnect it
   or stop the station.
3. A receiver that was never configured asks for a **first configuration**: choose the center frequency and press
   **Start**. The station picks the sample rate closest to 2.4 MS/s that the receiver supports and a modest gain.
   Change the gain afterwards in the **Receiver** dialog (see [Gain](#gain)).
4. The plot appears and moves. **State** says *Live* while frames arrive.

A receiver that a **reception** (a running pipeline) is using shows its spectrum too, at the frequency of the
reception: a badge names the reception and its satellite, the markers show the downlink of that satellite, and the
frequency cannot be changed here (stop the reception first). The **gain** can still be changed in the **Receiver**
dialog when the receiver allows it while it receives, to see whether the signal improves.

## Reading the plot

- **Horizontal axis.** The frequency in MHz. At zoom 1x the plot shows the whole band the receiver captures: the
  **center frequency** plus and minus half of the **span** (the sample rate). The dashed line is the center.
- **Vertical axis.** The level in dBFS, decibels below the strongest signal the receiver can represent (0 is full
  scale). A flat, noisy floor is the receiver's noise; a narrow peak is a signal.
- **Smoothing.** The trace glides between frames instead of jumping: it rises quickly (*attack*) and falls more
  slowly (*decay*), like a desktop receiver. Only the drawing is smoothed; the readout, the markers and the signal
  quality use the frames as received. Change or switch it off in **Display**.
- **Readout.** *State*, *Center*, *Span*, *Frame rate* (how many frames per second this screen receives), *Peak
  level* (the strongest point of the last frame) and *Noise floor* (the estimate the receiver sends).

## Controls

Above the plots:

| Control | What it does |
|---|---|
| **Center frequency**, **Tune** | Retunes the receiver (only when no reception uses it; otherwise the frequency is only shown). The unit (MHz or kHz) is chosen next to the field. A frequency the receiver cannot reach is refused before sending. |
| **Zoom** and **Zoom position** | Enlarge part of the band (2x to 16x) in the spectrum and the waterfall together. It enlarges what is received: it does not ask the receiver for more detail. |
| **Pause** / **Resume** | Freezes the plots on the last frame and stops the station from sending frames to this screen. Resume asks for fresh ones. |
| **Auto scale** | Fits the level scale to the signal: the top 10 dB above the peak, the bottom 20 dB under the noise floor, and the waterfall colors around the noise. The first frames are fitted this way until you choose a scale yourself. |
| **Display** | The display options (below). |
| **Receiver** | The frequency and the gain of the receiver. |

With the mouse, when no reception uses the receiver:

- **Drag** the spectrum or the waterfall sideways to retune: the plots follow the pointer and the receiver is
  retuned (to a whole kilohertz) when you let go.
- **Click the frequency scale** under the spectrum to tune to that frequency.
- A plain **click** on the plot still places a marker (see [Markers](#markers)).
- **Drag the level scale** on the left of the spectrum up or down to move the trace, and turn the **wheel** over it
  to change the range (with the keyboard: arrow keys for the level, Page Up and Page Down for the range).

While a reception uses the receiver, dragging moves the zoomed view instead, and the frequency scale tunes nothing.

The **Display** dialog has four tabs:

| Tab | What it holds |
|---|---|
| **Spectrum** | **Colors**: *Receiver (dark)*, the default, a desktop-receiver plot that is the same in both themes; *Interface theme*; or *Custom*, with your own background, grid, labels, trace and fill. **Fill under the trace**. **Reference level** and **Range**. **Smoothing** (Off, Light, Medium, Strong) with the **Attack** and **Decay** sliders. |
| **Waterfall** | Color map, levels, rows per second, line height and *Clear history* (see [The waterfall](#the-waterfall)). |
| **Analysis** | **FFT size** (more points separate close signals; fewer give a faster trace; only the sizes this computer allows), **FFT window** (*hann* is a good general choice), **Update rate** (the most frames per second the station computes) and [Averaging](#averaging). Shown to an account that may change the spectrum settings. |
| **Peak hold** | See [Peak hold](#peak-hold). |

The choices of the *Spectrum* and *Waterfall* tabs are kept **in this browser** and change nothing on the station.
The FFT size, window, update rate and averaging belong to the receiver: they apply to every screen that shows its
spectrum and are kept until the station restarts. The center frequency belongs to the receiver too, so a change of
it is a change for everything that uses the receiver.

A hidden browser tab stops receiving frames by itself and starts again when you come back to it.

## Peak hold

Turn on **Show peak hold** (Display, *Peak hold* tab) to draw a thin line at the highest level each frequency has reached.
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

The averaging (Display, *Analysis* tab) makes the receiver average the power of successive spectra before the trace is drawn, which
smooths the noise so weak signals and the noise floor stand out. **Block of spectra** publishes the mean of 2 to 256
spectra as one frame (the update rate falls by the same factor); **Exponential** follows the signal continuously and
the **Time constant** says how long it takes to follow a change (about 63 % of a step after one time constant).
Averaging works on power, not on decibels, and at the full FFT resolution, and it restarts when the FFT, the
center frequency or the span changes. The trace and the waterfall show the averaged spectrum and a badge says which
averaging is in force.

The tab also shows the **noise floor estimate** the receiver publishes with each frame: the median level of all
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

The **Gain** part of the **Receiver** dialog sets the gain of the receiver while you watch the spectrum. Its controls come from what the
receiver reports it supports: one overall gain, one control per stage (in decibels or as a position), or a preset,
and an **Automatic gain control** switch. A control the receiver does not have is not shown, and a receiver without
gain control says so. A change is sent a moment after you stop moving the control, so dragging a slider is one
command; the values shown are the ones the receiver reports as applied, and the spectrum shows the effect at once.
Turning the AGC on makes the receiver adjust the gain itself, so the manual gain may have no effect. Choosing
another way of setting the gain applies the lowest values of that way.

While a reception uses the receiver, the gain and the AGC stay available when the receiver accepts them while it
receives (the station applies them at once, without stopping the reception; the frequency stays the reception's).
The controls are disabled, with the reason shown, when the reception does not allow it and on a receiver that does
not accept gain changes while it streams. When the receiver or the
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

Right under the spectrum, the **Waterfall** shows its history. Each row is one moment, **the newest at the top**;
the picture scrolls down by one line for every new row, like a desktop receiver, from the moment the page opens: the
lines not received yet keep the first color of the map (the color of no signal), and nothing is stretched while the
history fills. The horizontal axis is the same frequency scale as the spectrum and the labels on the left are the
**clock times** of the rows. The color of a point is its level: the weakest levels have the first color of the map
and the strongest the last. A steady signal is a vertical line; a signal that comes and goes is a dashed line; a
signal that drifts is a slanted line. When the bins outnumber the pixels, a pixel shows the strongest of its bins,
so a narrow signal is never lost.

In **Display**, *Waterfall* tab:

| Control | What it does |
|---|---|
| **Color map** | Receiver (blue, cyan, yellow, red; the default), Classic, Viridis, Heat or Grayscale. A bar shows the map. |
| **Follow the spectrum scale** | The first color is the bottom of the spectrum plot and the last its top. |
| **Lowest level** and **Highest level** | The levels at the first and the last color, every 5 dB. Raise the lowest level until the noise floor turns dark, and lower the highest level until weak signals show. The highest is always at least 10 dB above the lowest. *Auto scale* sets them around the noise floor. |
| **Rows per second** | *Every frame* (the default: one line per spectrum frame), or 30 down to 1 row per second. A lower rate covers a longer time in the same picture. |
| **Line height** | 1 to 4 pixels per row: taller lines scroll faster and cover less time. |
| **Clear history** | Empties the waterfall. The tab also shows how many rows are kept (at most 2 048). |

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

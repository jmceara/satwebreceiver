# Reception Quality

**Reception Quality** (menu *Reception*) draws how the reception is going, as charts over time. Use it to see whether
a change to the dish pointing, the gain or the cable made the signal better or worse, and to find out when a problem
started. Everything on the page was measured or computed by the station; a figure the station cannot give is shown as
unavailable, never as zero.

## Choosing the time range

The tabs above the charts choose the range: **Live** (the last 15 minutes, then new values as they arrive, without
asking the station again), **1 hour**, **6 hours**, **24 hours**, **7 days** and **30 days**. The range is kept in the
address, so you can reload the page or send the link. Times are always **UTC** and the zone is written on the chart.

The station keeps one summary per minute for a number of days that you set in the configuration (*Monitoring*, quality
history; 30 days by default). Ranges longer than that are not offered. For a long range the station groups minutes
into points; the line above the charts says how many minutes each point stands for. Where a band is drawn, its edges
are the smallest and the largest value of the point and the line is the mean. A gap in a line means there was no
measurement then (the pipeline was stopped, for example).

If the history is turned off in the configuration, the page says so: the **Live** range still works, the others show
nothing new.

At the top of each chart the page shows the current value. A value marked *estimated* is an estimate, not a
measurement.

## The charts

**Lock and pipeline state.** Whether the receiver is locked on the signal. The station does not publish this as a
measurement yet, so the card says *Not Implemented*. The counters of synchronized frames and of lost synchronization
(see [Dashboard](dashboard.md)) are the nearest figures.

**Carrier frequency offset.** How far the signal carrier is from the frequency you tuned, in hertz. A small, steady
offset is normal (the satellite and the receiver clock differ slightly). An offset that drifts steadily is normal too
for a satellite that moves; a large, jumping offset usually means the signal is too weak to follow.

**Viterbi corrections.** The share of received symbols that the first error corrector (Viterbi) had to fix. Think of it
as how noisy the signal is on arrival. A rising value means a weaker or noisier signal: check the dish pointing and
the cable, and whether the gain is too low (too little signal) or too high (the receiver is overloaded). The station
publishes this only as a rate, not as a count.

**Reed-Solomon corrections.** The second error corrector (Reed-Solomon) repairs whole bytes. The chart shows how many
it repaired per second. A little is normal. A steadily high rate means the Viterbi stage is leaving many errors, which
usually comes before frames are lost: improve the pointing or the gain. The count of frames Reed-Solomon could *not*
repair is the most telling figure of all, because those frames are lost for good, but the station does not publish it
yet, so it is not drawn.

**Valid frames per second.** Frames that passed every check, per second. This is what actually turns into images.
When it drops to zero for good, the reception is no longer decoding, whatever the other charts show.

**Packets lost.** Packets the station knows it missed since the pipeline started, added over all pipelines. A line
that stays flat is good; a line that rises means the link dropped data and the images will have missing areas. The
loss of each virtual channel is not published, so the chart shows one total.

**Signal-to-noise ratio.** How far the signal is above the noise, in decibels. The station does not publish this
figure for a reception yet (the band measurement of the [SDR Manager](sdr-configuration.md) is a separate, spectrum
based figure), so the card says *Not Implemented*.

**Sample loss and buffer overruns.** Samples lost before decoding and buffers that overflowed, both counted since the
start. These are not about the signal but about your computer or the USB link: if the lines rise, the computer is too
busy or the receiver cable or port is struggling. Close other programs, use a USB 3 port or lower the sample rate.

## Receiver setting changes

Below the charts, **Receiver setting changes** lists, for the chosen range, the gain, the AGC and the Bias-T each reception started with
and every change made while it ran (from the field mode, the Signal tab or the SDR Manager), with the time in UTC and the reception. A change
made during a reception is also a **dashed line** on every chart, so you can see whether the Viterbi rate or the frames changed when the gain
did. Who made the change is shown as *operator (no sign-in yet)* until the station has sign-in.

## Reading the charts together

- **Viterbi and Reed-Solomon rise while the offset stays calm:** the signal weakened. Point the dish again or adjust
  the gain.
- **Everything is steady but valid frames fall:** look at sample loss and overruns first.
- **A single dip in all charts:** something passed through the beam or the cable moved; if it repeats at the same
  time, look for interference.
- **Before and after a change:** use the same range (for example 1 hour) and compare the level the charts settle at. A gain, AGC or Bias-T
  change is a dashed line on the charts and is listed under them.

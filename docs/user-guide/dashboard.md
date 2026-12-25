# Dashboard

The Dashboard is the first page of the interface. It shows what the station knows about itself, with
real values only. What is not available yet is said to be unavailable; nothing is estimated or made up.

## The default dashboard: Widgets and story

A person who has not chosen another style sees *Widgets and story*. It reads in the order of a story: what is happening now,
what was received, how the station is doing.

- **Top of the page.** The station name, the **dashboard style** drop-down, the **time range** of the page (15 min, 1 h, 6 h, 24 h, 7 d),
  **Pause** and **Edit dashboard**.
- **Dashboard style.** Choose another dashboard in the drop-down, without opening the settings; the choice is saved for you. A style marked *(coming soon)*
  is not available yet and cannot be chosen.
- **Pause** stops the figures and the charts where they are, so you can read them, and says since when. *Resume* goes back to the live values.
- **Time range.** Every chart and number card of the page follows it, and it is kept in your layout. A chart also has its own range, under **More chart controls** (with the comparison and
  the zoom; the button appears beside the chart types when the pointer is on the card, and on a touch screen a second tap on the chosen type opens them): a choice made there holds until you change the range of the page.
- **Theme and density.** The button at the right of the top bar changes between light and dark. *Configuration → General → My interface* has the style, the theme (also *system*), the
  density and the menu, each with *Use the station default*. On a phone the style is chosen there.
- **Order.** The station story with the newest image, and the health of the computer; four number cards (signal-to-noise ratio, images received, processing ratio,
  packets lost); the reception timeline and the active notices; the signal chart and the quick actions; the latest images (including the coloured composites
  when the station makes them); the chart of packets and the event log; and **All metrics**, closed until you open it.
- **Presets.** *Owner* (default), *Operator* (signal, charts and the receiver) and *Minimal* (the story, the alerts and the timeline), in the picker of edit
  mode. A station default can be set in *Configuration → Interface*.
- **What you choose in a chart is kept.** The type of a chart (line, area, bars, table) and the series you switch off in its legend are saved in your layout
  and follow you to another device. Edit mode saves with *Done*; a range, a chart type or a legend choice is saved at once.
- **Computer, tablet and phone.** The page rearranges itself; on a phone the small cards stand two by two. On a phone the order and the height change, the width is fixed. Everything works with the
  keyboard and by touch. Two fingers on a chart zoom it; one finger scrolls the page.
- **The blocks of the dashboard of before** (General information, System resources, SDR, Processing) are widgets: *Add widget* → *General information* and so on
  (*Table of values*, *Computer health*). Nothing was removed; the default layout simply does not repeat them.

## Clean analytics

*Clean analytics*, in the **dashboard style** drop-down, has few cards for each subject and four pages: *Overview*, *SDR*, *Processing* and *Storage & system*.

- **Station health**, above every page: a proposed score from 0 to 100 for the last hour, and what took points. It is an estimate: it raises no alert. Choose a reason to go to the chart that
  explains it. When nothing is being received there is no score, and the page says why.
- **Range, Compare and Live** are for the four pages. *Compare* draws the period before in each chart, dashed (not for 7 days). *Live* holds the figures where they are; choose *Resume* to go on.
- **Packet loss** is the share of the packets that did not arrive whole. The card counts since the station started; its small line and the comparison are of the chosen range.
- **Reception path** follows the data from the samples to the stored images, and shows where they were lost.
- Drag across a chart to zoom in all of them; *Reset zoom* is in the line under the pages.

## Mission control

*Mission control*, in the **dashboard style** drop-down, shows everything at once on one dense page.

- **On top**, the state of the station, the satellite, the carrier, the reception and the alerts; each opens its page. Under it, the main figures, each compared with an hour ago. Choose which ones in *Edit dashboard* → *Options*.
- **The bar** has the time range, *Pause* and the zoom. Drag across the thin line below it, or across any chart, and every chart shows that window; drag the window to move it. *Reset zoom* shows the whole range again.
  The small triangles are the moments when the lock was lost.
- **Pipeline health** follows the signal from the receiver to the stored images, with a warning at the step that loses data.
- **Recent events**: choose one and the charts go to its time.
- **Each chart** can be lines, areas, bars or a table. In areas and bars, a level such as the SNR goes from its minimum to its maximum.

## Signal chain

*Signal chain*, in the **dashboard style** drop-down, shows where the signal is lost between the antenna and the stored images.

- **The sentence at the top** says what is being received and names the largest real loss.
- **The ribbon** has one block for each stage. What goes on stays in the ribbon; red arrows are what was lost, grey arrows are what your own settings leave out. Choose a stage to see what it does, its figures and its charts.
- **What left the chain, and why** lists the same losses, the largest first. *Lost* is damage, for example packets that never arrived; *On purpose* comes from your settings and is not a problem. Choose a row to open its stage.
- **History** shows one group of measurements at a time: choose it above the chart, or choose one of the figures under the ribbon. Drag on the chart or on the strip under it to zoom.
- **Constellation** shows the received symbols: two (or four) tight clouds are a clean signal, one wide cloud is a weak one. The *Eye* view is *Unsupported*: the station does not provide it.

Each style keeps its own layout: when you go back to *Widgets and story*, it is as you left it.

## General information

Five values, kept up to date while the page is open:

| Value | Meaning |
|---|---|
| System state | The state of the application, with one of these names: `Available`, `Running`, `Stopped`, `Initializing`, `Warning`, `Error`, `Not Implemented`, `Unsupported`. The names are the same in every language. For `Warning` and `Error` the reason is written next to the name. |
| Uptime | How long the application has been running, as `hours:minutes:seconds`, with days in front after one day (`2 d 03:04:05`). It advances every second between updates. |
| Operating system | Name and version of the system of the computer. |
| Hardware model | The model of the computer when it reports one, for example a Raspberry Pi. |
| Software version | The version of SatWebReceiver. |

A value the computer could not tell is shown as **—**. It never means zero; it means *not available*.

## Recovery after an unexpected shutdown

When the previous run ended without its normal stop (a power cut, a crash, a forced stop), the next
start checks the configuration, the database and the files left half written, and the Dashboard
opens with a notice at the top: **The previous run ended unexpectedly**. It says when it was detected,
whether something needs your attention, how many files were handled and how many operating states
were restored. The system state shows `Warning` while the notice is open.

**Show the details** opens the recovery report:

| Part | What it says |
|---|---|
| Run that ended | When it had started and its version; *Unknown* when the stop left no readable record |
| Operating state | Whether what was running before was resumed, or why not: resuming is turned off, the database is not available, or the station stopped unexpectedly several times in a short period |
| Verifications | Configuration, Database and Files, each *passed*, *recovered*, *problems remain* or *could not be verified* |
| Files | Each file handled: a temporary file removed, an interrupted operation completed or undone, or a file left in place because it could not be decided. Received data is never deleted |
| Restored states | Each operating state, restored or not with the reason |

**Acknowledge** closes the notice (operators and administrators); the state returns to `Running` once no
report is open. The notice stays, also after a restart, until it is acknowledged. Nothing appears after
a normal stop. What to do with each result: [Recovery](../operations/recovery.md#what-to-do-1).
The options that decide the resumption are in Configuration, General, in the Advanced mode.

## System resources

The **System resources** card shows how busy the computer is, while the page is open:

| Meter | Meaning |
|---|---|
| CPU | Use of the whole processor, in percent. Under the bar: how much of it SatWebReceiver uses and how many cores the computer has. |
| Memory | Memory in use, in percent. Memory that the system can free at once (cache) counts as free. Under the bar: used and installed memory and the memory of SatWebReceiver. |
| Temperature | Processor temperature in °C. On a Raspberry Pi the line under the bar says whether the board is **throttling** (the firmware is lowering the speed because of heat or low voltage). |
| Storage | How full the disk that holds the data directory is, in percent, with the free and the total space under the bar. If the data are on more than one disk, each one has its meter. |

Under the meters, **Space used by** lists how much space each kind of data takes (today the whole data
directory and the logs; recordings, products and backups are listed when they exist). A figure marked
**estimated** is still being counted, or some files could not be read: the real value is at least that
high. **—** next to a name means the folder does not exist.

When a disk reaches the **warning** level the meter says so; the application also writes a line in the
log (`storage volume …: normal -> warning`), and another when the disk is back to normal. Nothing is
deleted by the application when the disk fills up in this version: free space yourself.

When a value reaches its **warning** or **error** level, the meter says so in words
(*warning level reached*, *error level reached*) and changes color. The levels depend on the board and
can be changed in the configuration (`cpuWarningPercent`, `cpuErrorPercent`, `memoryWarningPercent`,
`memoryErrorPercent`, `temperatureWarningCelsius`, `temperatureErrorCelsius`, `storageWarningPercent`,
`storageErrorPercent` in
`processing.profileOverrides`; see the [configuration guide](../operations/configuration.md)).

A meter with **—** has no value: the computer does not offer it (for example, the temperature on
Windows or on a board without a sensor), or the first reading is not ready yet (the CPU needs two
readings). It never means zero. A value marked **estimated** is a guess, not a measurement. Under heavy
load the card refreshes less often, to leave the processor to the reception.

## When the connection is lost

The top bar shows the connection. While the browser cannot reach the application, the values that change
(state and uptime) are marked **outdated** and the uptime stops. They are updated again, and the mark
disappears, when the connection returns. The software version and the other fixed values are not marked.

If the first request fails, the General information card shows a message, the request identifier
(`Request ID: …`) and a **Try again** button. Give the identifier to whoever helps you: it finds the
matching line in the log.

## Processing

The satellite, the pipeline (plugin and pipeline names) and the state of the selected instance, then the
processing rate and ratio, latency, packets received and lost, decoding errors, files reconstructed,
images received, last reception, data errors and automatic restarts. Any other `pipeline.*` measurement a plugin
declares (for example lock or error-correction statistics) is listed with its own unit and, when it
declares thresholds, the warning and error colors. When several instances exist, a selector chooses which
one the satellite, pipeline and state describe.

The counters are the sum of every pipeline: the backend does not publish per-instance counters yet, and the
block says so when more than one instance exists. A value no pipeline provides is shown as "—", never as
zero. The last reception is the time (UTC) at which the last product was stored on disk; it is "—" until
a product was stored. "Images received" counts the images the pipeline delivered, complete or incomplete;
it is "—" for a pipeline without an image handler. With the GOES HRIT pipeline
the block also lists the signal level, the carrier offset and the channel error rate, each marked as an
estimate, the frames decoded, the octets Reed-Solomon corrected, the EMWIN products, the files stored as
received and the products stored ([GOES HRIT reception](goes-hrit-reception.md)). A link opens the Pipeline
Manager.

## SDR

The SDR block shows the receiver the station uses: the first one that is open, otherwise the first listed
(a selector appears when there are several). It lists the model, manufacturer, reception state, frequency,
sample rate, gain, AGC, Bias-T and sample loss, read from the device status and kept current by the
`sdr.status` channel. A value the receiver does not report is "—", and a feature it lacks is `Unsupported`;
a receiver that is not open shows no settings. While it is open, the block also shows the signal quality
and the SNR of the band selected in the Spectrum Analyzer. Both are calculated from the spectrum, not
measured by the receiver, and say so; with no band selected they are "—". The RSSI has no source yet and
is `Not Implemented`. A Bias-T state that was only commanded is marked as such. A link opens the SDR Manager.

## Widgets you can add (tasks 409 and 410)

*Edit dashboard → Add widget* offers these widgets. Each shows what the station has measured, or says why it cannot.

| Widget | What it shows |
|---|---|
| Number card | One measurement with its unit, a small line of the last hours and how it changed. The card is coloured only for measurements that have limits (for example the processor), and the state is also written. |
| Time-series chart | One or more measurements over time. Choose the range (15 minutes to 7 days), the type (line, area, bars or a table of the values), compare with the period before (not for 7 days), zoom and reset. Click a name in the legend to hide a line. With the keyboard, focus the chart and use the left and right arrows to read the values one by one and `+` and `-` to zoom. A counter is drawn as how much it grew per minute. A gap in the line means nothing was recorded. Times are UTC. |
| Gauge | One measurement on a dial with its limits. |
| All metrics | Every figure of the station in four groups, with a search. **+** adds a card of the figure to the dashboard; the check mark takes it away. |
| Station story | The newest image (only if you may see images), what the reception is doing now, the satellite, the last image, the images received since the start, the signal-to-noise ratio (SNR, an estimate from the spectrum) and how long the station has been running, with *View image* and *Open gallery*. A figure without a source is **—**. |
| Reception timeline | The images received in each hour of the last 24 (UTC), from the history. An hour without a count has no bar; it does not mean zero. Choose an hour to see it in the charts of the page. |
| Notices | The alerts that are active now, with their severity in words, a link to where each is handled, a button to acknowledge it and a link to all alerts (needs the alerts permission). |
| Quick actions | Links to the gallery, the receivers, the pipelines and the antenna, each with its state. |
| Latest images | The newest images; each opens in the Image Viewer. |
| Event log | Alerts and receptions in order of time, with their level. You see only what your permissions allow. |
| Health summary | A score from 0 to 100 for the last hour, with the points each part takes (lost packets, lock, signal margin, synchronisation losses, the computer). **It is an estimate**, not a measurement: it raises no alert and controls nothing. With no running pipeline, or no data to count the losses, there is no score and the widget says why. |
| Spectrum (Advanced mode) | The spectrum of a receiver that is already open. It never opens or tunes a receiver; with none open it links to the Spectrum Analyzer. |

In the options of a widget, a measurement is chosen from the list the station really keeps. A measurement the station keeps no history of is not offered.
If the station has history switched off (*Configuration*), the chart widgets say so instead of drawing.

## Information that is not available yet

No block of the dashboard is in the `Not Implemented` state any more; a single value without a source
(the RSSI) is marked on its own.

## Related

- [Getting started](getting-started.md)

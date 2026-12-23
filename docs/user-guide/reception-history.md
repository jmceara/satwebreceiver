# Reception History

**Reception History** (menu *Reception*) lists every reception the station recorded. A reception is one run of a
pipeline: it is recorded when the pipeline reaches the *Running* state and closed when it stops or fails. It answers
"what did my station receive, when, and how did it go?". Everything on the page was recorded by the station; nothing is
a sample.

## The list

Each row is one reception:

| Column | What it says |
|---|---|
| **Start (UTC)** | When the pipeline reached *Running*. Times are always UTC and the zone is written next to them. Select the heading to reverse the order (newest first by default). |
| **End (UTC)** | When it ended, or *In progress*. |
| **Duration** | From the start to the end; a reception in progress counts up. |
| **Satellite** | The satellite profile. *Playback* marks a reception whose samples came from an IQ file, not from a receiver. |
| **Pipeline** | The pipeline that ran. |
| **How it ended** | *In progress*, *Stopped* (you stopped it, or its source ended), *Error* (the pipeline failed) or *Interrupted* (see below). |
| **Products** | How many files and images the reception stored. |

Above the table you can filter by satellite, pipeline, how it ended and a range of UTC days, and choose how many
receptions each page shows. The filters, the order and the page are applied by the station, so a long history stays
fast, and they are kept in the address: reload the page or send the address and the same view opens.

**Export.** Above the table, *Export N receptions as CSV / JSON* downloads every reception the filters match (up to 100 000), not only
the page on screen. The files and their columns are described in [Exporting your data](export.md).

A reception in progress updates by itself while the page is open; the list does not ask the station again on a timer,
it follows notices of what changed.

With nothing recorded the page says so. Start a reception (see [Pipeline Manager](pipeline-manager.md)) and it
appears here. When filters match nothing, the page says that instead and offers to clear them.

## The detail

Select the start time of a row. The detail shows:

- **Configuration.** The instance, the satellite profile, the plugin and the pipeline with their versions, the source
  (a receiver with its model and serial number as the driver reports them, or the IQ file), the centre frequency and
  the sample rate in use, and when it started and ended. A reception started by the pass gate (*Start and stop with the
  passes of the satellite*, [Configuration](configuration.md)) also shows its **predicted pass**: the maximum elevation and
  the predicted rise and set. They are an estimate from the orbital elements, not a measurement.
- **Statistics.** Packets received and lost, decoding errors, files reconstructed, images received, sample loss and
  buffer overruns, and the signal quality as minimum, average and maximum of the indicator the pipeline measures
  (today the modulation error ratio of the GOES HRIT demodulator, in dB). These are copied from the metrics of the
  pipeline and of the acquisition while the reception runs and when it ends. **A value the pipeline does not provide is
  shown as "—", never as zero**: for example, a pipeline without a signal indicator has no signal quality.
- **Products received.** The thumbnails of what the reception stored; select one to open it in the
  [Image Viewer](image-viewer.md).

## Interrupted receptions

If the application stops unexpectedly (a power cut, a crash) while a reception runs, nobody can say how it ended. At
the next start the station closes that record as **Interrupted**. Its statistics are those of the last *checkpoint*
(the station writes them every few seconds to a minute while a reception runs), and its end time is that checkpoint,
marked *last checkpoint*. If the application stopped before the first checkpoint, the end time and the duration are
"—": the station does not guess them.

## Good to know

- The history is kept; no policy deletes its rows. Received files are governed by the retention policies.
- The history is part of the metadata backup, because it cannot be rebuilt from the files.
- Writing the history never delays reception: it happens on its own thread, and a database that does not answer is
  logged while the reception goes on.

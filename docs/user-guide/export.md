# Exporting your data

The station can hand its records to a spreadsheet or a script. This page covers the **reception history** as a CSV or
JSON file. Other exports (the product list and a product's metadata) follow the same rules and will be described here
when they exist.

An export only reads. It never changes a stored file or record, it runs after reception and storage in importance, and
nothing is exported unless you ask for it.

## Exporting the reception history

Open **Reception History** (menu *Reception*), set the filters you want (satellite, pipeline, how it ended, a range of
UTC days) and choose the order. Above the table, **Export N receptions as CSV / JSON** downloads **every** reception the
filters match, not only the page on screen, in the order shown. The button says how many rows the file will hold.

Good to know:

- A file holds **at most 100 000 receptions**. With a longer history the file stops at the limit (the first rows of your
  order) and the page says so. The download also states it in the headers `X-Export-Total` (how many matched),
  `X-Export-Rows` (how many it holds) and `X-Export-Truncated`, so a script does not have to guess; the CSV has no line
  that is not data.
- The file holds the receptions that had started when you asked. One that starts while the file is written is not in it.
- A reception **in progress** is in the file, marked `inProgress` = `true`, with no end time and no duration.
- Only two exports run at once; a third is told to try again in a moment.
- Scripts can call `GET /api/v1/receptions/export?format=csv` (or `json`) with the same filters as the list
  (`satellite`, `pipeline`, `end`, `from`, `to`, `order`). It needs the permission to view receptions.

### The CSV file

UTF-8 without a byte order mark, comma separated, one header row, lines ending in CR LF, quotes only around a value that
needs them, `.` as the decimal separator. Times are RFC 3339 in UTC (`2026-12-23T10:00:00.000Z`). An **unknown value is an
empty field, never zero**: an empty `packetsReceived` means the pipeline does not provide it, `0` means none arrived.

A text that starts with `=`, `+`, `-`, `@`, a tab or a carriage return is written with a leading apostrophe, so a
spreadsheet does not run it as a formula (a name or a failure code could be anything). Numbers and times are never
changed: a negative number stays a number.

### The JSON file

One object: `format` (`swr.receptions`), `version` (1), `generatedAtUtc`, `total`, `truncated` and `items`. Each item is a
flat object with the column names below; an unknown value is `null`, and a text is written as it is.

### Columns of the reception export

Format `swr.receptions`, version 1. A new column is added at the end without changing the version; removing, renaming or
changing the meaning of one raises the version, so select columns **by name**.

| Column | Meaning and unit |
|---|---|
| `id`, `instance` | The identifier of the reception and the pipeline instance. |
| `startedAtUtc` | When the pipeline reached *Running* (UTC). |
| `endedAtUtc` | When it ended (UTC); empty while it runs, and for an interrupted reception that wrote no checkpoint. |
| `endedAtIsCheckpoint` | `true` when the end is the last checkpoint of an interrupted reception, not a measured end. |
| `inProgress` | `true` while it runs. |
| `durationSeconds` | Seconds from the start to the end; empty when there is no end. |
| `endReason`, `endDetail` | `stopped`, `error` or `interrupted` (empty in progress); the failure code of an `error`. |
| `lastCheckpointAtUtc` | When the statistics were last written (UTC). |
| `satellite`, `satelliteVersion` | The satellite profile and its version. |
| `plugin`, `pluginVersion`, `pipeline`, `pipelineVersion` | What ran. |
| `sourceKind` | `device` (a receiver) or `playback` (an IQ file, not a live reception). |
| `sourceModel`, `sourceSerialMasked` | The receiver model and its serial with all but the last characters replaced by `*`. The full serial and the device identifier are never exported. |
| `frequencyHz`, `sampleRateHz` | Centre frequency in hertz; sample rate in samples per second. |
| `passGated` | `true` when the pass gate started it for a predicted pass. The predicted rise, set and elevation are not exported, because a few of them reveal where the station is. |
| `packetsReceived`, `packetsLost`, `decodingErrors`, `filesReconstructed`, `imagesReceived` | Counts. |
| `sampleLoss`, `bufferOverruns` | Samples lost and buffer overruns of the acquisition during the reception. |
| `qualityIndicator` | The signal indicator the pipeline measures (today `mer_db`). |
| `qualitySamples` | How many measurements the summary has. |
| `qualityMin`, `qualityAvg`, `qualityMax` | Minimum, mean and maximum of the indicator, in its unit (dB for `mer_db`). |
| `productCount` | How many products the reception stored. |

The location of the station never appears in an export.

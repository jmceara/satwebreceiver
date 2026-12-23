# IQ recording

An IQ recording stores the raw samples of a receiver on disk, exactly as the receiver delivered them.
A recording lets you replay a reception later, compare results, report a problem, or build reference data
for the project. Recording does not disturb the reception: if the disk is too slow, the recording loses
blocks and says where, while the reception continues normally.

There is no recording screen yet: recordings are started and stopped through the Web API or at startup.
A control will be added to the SDR Manager when that screen exists.

## Before you start

- The receiver must be **connected** (with `connectAtStartup` in its entry, see
  [configuration](../operations/configuration.md#sdr-device-entries)). Starting a recording starts the
  sample stream of the receiver if it is not running.
- Recordings are large: at 3 MS/s an Airspy Mini writes 12 MB per second, about 43 GB per hour. By default a
  recording stops at **4 GiB** or **1 hour**, whichever comes first, and the station always keeps **512 MiB**
  of free space on the disk: a recording is refused below that and stops when the free space falls below it.
- At most four recordings run at the same time, one per receiver.

## Start, stop and list

With the station on the same machine (replace the device identifier with the one of your receiver, shown in
the logs and, later, in the SDR Manager). A request that changes something must carry the `Origin` of the
station, as a browser does:

```bash
curl -X POST http://127.0.0.1:8790/api/v1/recordings -H "Origin: http://127.0.0.1:8790" -H "Content-Type: application/json" -d "{\"device\": \"airspy:sn:A74068C82F6B6D5F\", \"maxDurationSeconds\": 600}"
```

```bash
curl http://127.0.0.1:8790/api/v1/recordings
```

```bash
curl -X POST http://127.0.0.1:8790/api/v1/recordings/iq-20261112t050457z-000/stop -H "Origin: http://127.0.0.1:8790"
```

`maxSizeMib` (1 to 1 048 576) and `maxDurationSeconds` (1 to 86 400) are optional and replace the defaults
for that recording. The listing shows each recording with its state (`recording`, `complete`, or `incomplete`
when the station stopped abruptly during it), its size, the number of loss markers and why it ended
(`requested`, `shutdown`, `size_limit`, `duration_limit`, `low_space`, `source_ended` when the receiver was
disconnected, `rate_changed` or `format_changed` when its settings changed, `write_failed` when the disk
refused).

To record every time the station starts, set `"recordAtStartup": true` in the entry of the receiver (with
`"connectAtStartup": true`); the recording starts as soon as the receiver is connected and stops at a limit
or when the station stops.

## Recording a pass automatically

An instance with a [pass gate](../operations/configuration.md#pipeline-instances) can record the IQ of each pass: on the
Configuration page, in the reception, switch on **Record the IQ of each pass** (`passGate.recordIq`, off by
default; the source must be a receiver). The recording starts just after the reception of the pass starts and
stops just before it stops, so it covers the pass and the margins. The limits above apply (4 GiB, 1 hour, 512 MiB
free): a recording that cannot start, or that a limit ends early, is logged (category *Pipeline*, with the
recorder's code) and the reception goes on. Each pass is a recording of its own; the validation report of the
reception lists the ones that cover it. Choose a low sample rate (1 to 2 MS/s is enough for 137 MHz) so that a
pass of about 15 minutes fits in 4 GiB.

## The files

Recordings are in the `recordings` folder of the data directory, two files each, named after the start time
in UTC:

- `iq-<date>t<time>z-<n>.sigmf-data`: the samples, unchanged (8-bit for an RTL-SDR, 16-bit for an Airspy).
- `iq-<date>t<time>z-<n>.sigmf-meta`: the description in the SigMF format, readable by tools such as
  Inspectrum, GNU Radio or SatDump: format, sample rate, frequency, start time, receiver, gain, the SHA-512
  of the data file, and a **loss marker** (`swr:sample-loss`) at every place where samples are missing.

## Playing a recording back

Every recording of the `recordings` folder, and every SigMF recording you copy into the `playback` folder of
the data directory, appears as a receiver named `file:sn:<name>` (driver "IQ file"). Connect it and start
it like a receiver: the station processes it exactly as a live reception. Its frequency, sample rate and
format are those of the file and cannot be changed; it has no gain and no Bias-T. Two settings of the
device (in its `deviceSettings`) choose how it plays:

- `pacing`: `real_time` (default) plays at the recorded speed; `fast` plays as fast as the station can
  process, without losing anything (for tests and batch processing).
- `loop`: `true` starts again at the beginning at the end of the file; otherwise the stream stops at the end
  and the receiver stays connected.

The places where the original recording lost samples are marked again during playback, so the result is
the same as during the reception. Files outside the `recordings` and `playback` folders are never played.

A raw recording from another tool (no SigMF description) is played once it is declared in the
`sdr.playbackFiles` option. Open the SDR Manager, press *Add a raw IQ file* and
fill in the name, the path, the sample format, the sample rate (samples per second) and the center frequency
(in MHz or kHz); no JSON is typed. The path is typed: it lies inside the `playback` folder of the data directory
(for example `playback/noaa19.raw`), where you copy the file, and the application is restarted to read the
change. The file then appears as the receiver `file:sn:<name>`; choose it in the SDR Manager to change its path, format, rate or
frequency in its *Settings*, or to remove it (the file itself is not deleted). SigMF recordings need no declaration: they
already appear as receivers. The same option can be written in `satwebreceiver.json`
([how](../operations/configuration.md#raw-playback-files)).

A frequency change during a recording is kept as a new segment; a change of sample rate ends the recording.
The station never deletes recordings: remove the files you no longer need (automatic retention comes in a
later version).

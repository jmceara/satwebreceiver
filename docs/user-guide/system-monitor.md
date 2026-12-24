# System Monitor

The System Monitor shows how the station itself is doing: the processor, the memory, the temperature and the storage.
It is in the **System** group of the menu (Advanced mode; the address `/system-monitor` always works).

## What is on the screen

- **System**: the state, the uptime, the operating system, the hardware model, the architecture and the software version.
- **CPU**: the total use, the use of this application and, when the station reports them, the use of each core. A chart shows the recent minutes.
- **Memory**: the percentage used, the size used and total, and what this application uses, with a chart.
- **Temperature**: the temperature of the processor and whether the processor is being throttled, with a chart.
- **Storage**: the space used of each volume, and the space used by the data of the station (logs, database, recordings and so on).
- **Degradation level**: how much the station has reduced work that is not reception because it is overloaded (Normal, Elevated, High, Critical). Reception itself is never reduced.
- **Processing metrics**: the CPU per thread role, the reception measurements of the station (sample rate, loss, buffer overruns and underruns, queue and pool use, recording latency) and the counters of the pipelines while one runs. If the station publishes none of them, this area says **Not Implemented**.

- **Search database of the received text**: the records waiting in memory, those written, **dropped records** (the memory buffer was full and its oldest record was discarded), failed writes, the age of the last write, the rows and the size of the database. See [the text index](../modules/text-index.md#monitoring).

- **GOES DCS** (in the processing metrics): files, messages decoded, kept and skipped by the platform filter, missed messages, block errors, files not of the decoded format, the age of the last file and the platforms heard in 48 hours. A dash means no DCS file was handled yet. See [GOES DCS messages](goes-hrit-reception.md#goes-dcs-messages).

## Reading the values

- A **dash** means the station cannot measure that value on this hardware or system. It is never a zero.
- **estimated** marks a value the station calculated approximately.
- A tile turns to the warning or error colour when the value passes the limits of the performance profile.
- **Stale** means the connection to the station was lost and the value is the last one received.

## History

The charts show the history the station keeps in memory (it is lost when the station restarts) and then follow the live values with no page reloads.
While the browser tab is hidden the charts stop; when you come back they are loaded again. A gap in a line means the value was unavailable at that moment.

### Long history

Besides the last minutes shown by the charts, the station keeps a history of its measurements for up to
7 days (*Configuration → Monitoring → Metrics history*, Advanced mode). It is kept in memory and written
to the data directory (the SD card, on a Raspberry Pi) only every 10 minutes by default, to spare the
card: about 144 writes and 3.7 MB a day. Stopping the station in order writes what is in memory; a crash or
a power cut loses at most the last interval. The history is read with `GET /api/v1/metrics/history`
([API](../modules/swr-api.md#metrics-history-task-406)); the dashboard charts that show it come with the
dashboard styles (tasks 409 and following).

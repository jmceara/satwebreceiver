# Troubleshooting

How to find out what went wrong. The first tool is the log; the station writes everything it does and everything that fails to it, and you can read it from the
browser without access to the machine ([user guide](../user-guide/logs.md)).

## Where the log is

- In the interface: **Logs** (`/logs`), live and history, with filters, search and export.
- On disk: the `logs` folder of the data directory. The current file is `satwebreceiver.log`; the rotated ones are `satwebreceiver.1.log` (the newest) up to
  `satwebreceiver.4.log`. One JSON object per line: `seq`, `time` (UTC), `level`, `category`, `message` and `fields`. The log never holds passwords, tokens or keys.
- The size is bounded: 5 files of 5 MiB by default, 25 MiB in all, and the oldest file is deleted when a new one starts. To keep a part of it, export it.

## What to look at first

| Symptom | Look in the Logs for | Also check |
|---|---|---|
| No images arrive | Category *Pipeline* and *Decoder*, level *Warning* and worse | The pipeline state in Pipeline Manager; the signal in Spectrum Analyzer |
| A device does not open or disconnects | Category *SDR*; the `device` field | The device list in SDR Manager; another program using the device |
| The interface is slow or a value is stale | Category *System* and the *Degradation level* in System Monitor | CPU, memory and temperature in System Monitor |
| Files are missing or the disk is full | Category *Storage*; the retention runs | Storage status in System Monitor; the Retention policies |
| Someone cannot sign in or is refused | Category *Security* (administrators only): sign-in failures, denied requests | The user and its role in Administration |
| "The accounts of the station cannot be read" | Category *Security*, on the station itself (`logs/` or `journalctl`): the credential store | [authentication.md](../security/authentication.md#accounts-that-cannot-be-read) |
| "Too many requests" in the interface, or a sign-in wait | Category *Security*: "request rate limit reached" (client, class, count) and throttled sign-ins | *Request rate limit* in System Monitor; a reverse proxy not listed in `network.trustedProxies`; tuning in [rate-limiting.md](../security/rate-limiting.md#tuning) |
| A screen shows "This screen stopped working" | Category *Frontend*: the component, the address and the start of the stack | Reload the screen; send the diagnostic bundle |
| The station does not answer from another device | Category *Network*: refused hosts and origins | [remote-access.md](../user-guide/remote-access.md) |

## Asking for help

1. Open **Logs**, **History**, and set the range of times around the problem. Select the level *Warning* to see only what failed.
2. Download the **diagnostic bundle**. It holds the latest 2 000 entries, the version and build, the platform and its performance profile, and the configuration
   without secrets.
3. Look through it before you send it: paths and device names of your installation are in it. The location of your station and every secret are not.

## When the interface cannot be reached

The log files are plain text. Read the latest lines of `satwebreceiver.log` in the `logs` folder of the data directory; the last lines of a start that failed
say why (a configuration that was rejected, a port already in use, a certificate that cannot be read). The recovery of the configuration is in
[recovery.md](recovery.md); the log levels are set in the configuration ([configuration.md](configuration.md)).

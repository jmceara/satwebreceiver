# Hardware campaign results

Result files of the real-hardware campaign of the SDR-HAL (task 045). How to run it, what each step
measures and how to read a result: [../../development/testing.md](../../development/testing.md#hardware-campaign).
Summary and comparison: [../sdr-overview.md](../sdr-overview.md#campaign-results).

One JSON file per run, named `<date>-<time UTC>-<driver>-<serial tail>-<host label>.json`, schema
`swr-hardware-campaign/1`. The serial is masked to its last four characters; no host name or network address
is recorded. A file is never edited after the run: a later run adds a new file, and the device document
says which one supersedes which.

| File | Device | Host | Outcome |
|---|---|---|---|
| `2026-11-25-220434-airspy-940b-raspberry-pi-4.json` | Airspy Mini …940B | Raspberry Pi 4, Linux ARM64 | `passed: false` only because the unplug and replug step failed: the soft replug left the unit unresponsive ([airspy.md](../airspy.md#real-hardware-tests)); every other step passed |
| `2026-11-25-221358-rtlsdr-0020-dev-pc-windows.json` | RTL-SDR Blog V3 …0020 | Windows 11 x86_64 | `passed: true`; lossless up to 2.56 MS/s ([rtl-sdr.md](../rtl-sdr.md#real-hardware-tests)) |

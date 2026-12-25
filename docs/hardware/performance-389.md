# Performance on the test machines (task 389)

Measured 2026-12-25, on **synthetic** images and rows, with the `measure_*` tests of `swr-image` (release build;
Raspberry Pi: cross-built ARM64, `nice 10`). Machines: Pi 3 B+ 904 MB (`pi-station-4`, under its soft temperature limit
during the run, `throttled=0x80008`), Pi 4 8 GB on a USB disk (`pi-station`, with its station running), Windows PC
(8 threads). One run of each test; the times inside are the runs the test repeats itself.

| Figure | Pi 3 | Pi 4 | PC | Budget | Result |
|---|---|---|---|---|---|
| Mark a 5424 x 5424 image | 4.2 to 4.9 s, peak 196 MiB | 1.7 to 1.8 s, peak 193 MiB | 0.7 s | under 20 s, under 200 MB on the Pi 3 | Time passes; the peak is at the limit |
| One USRadioguy colour rule on a full disk (3 rules) | 9.2 to 20.2 s, peak RSS 311 to 350 MiB | 3.7 to 7.8 s, the same memory | 1.1 to 2.3 s | under 250 MB | **Memory fails** (455) |
| False colour after the second channel | 8.5 s | 3.6 s | 1.1 s | — | — |
| Composition of a full disk, saved | 10.4 s | 4.3 s | 1.3 s | — | — |
| GIF, 24 frames of 768 px, 0 to 4 busy threads | 3.6 to 4.8 s | 1.2 to 2.1 s | 0.5 s | under 120 s on the Pi 3 | Passes |
| The same with the marked copy | 7.4 s (+4.0 s) | 2.7 s (+1.4 s) | 1.1 s | under 120 s | Passes |
| Image index of 30 000 rows: newest first; facets; grouped deep page | 14 ms; 529 ms; 851 ms | 5 ms; 206 ms; 408 ms | 2 ms; 78 ms; 138 ms | — (image gallery, not the text search) | — |

Filling the 30 000 rows took 745 s on the Pi 3 and 308 s on the Pi 4 (SD card and USB disk). The PC run of the GIF
with every core busy took 165 s while another build ran on the machine and is not a figure.

**Linux x86_64** (WSL Ubuntu, whole workspace, commit 17b8b78): 4577 passed, 3 failed, 82 ignored in 917 s; the three
failures also happen on Windows (454).

**Not measured yet:** native builds on the boards; the EMWIN and DCS reassembly; the SD write volume; FTS5 `optimize`;
the text and public gallery searches; the marking back-fill over 5 000 files; reception counters under these loads;
HimawariCast load. `pi-server-1` did not answer on SSH.

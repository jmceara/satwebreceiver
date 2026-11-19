# Goestools analysis

Study of Goestools (`goesrecv`, `goeslrit`, `goesproc`) with SatDump as second reference, and the
decision for every component: **port directly**, **reimplement in Rust**, **integrate through a
native library**, or **replace with a technically superior alternative**. Task 075; requirement:
[../requirements/goes-hrit.md](../requirements/goes-hrit.md). Nothing is implemented here and no
code is copied: algorithms are described in own words with the file path and commit of their origin.

Every number below is "**the value used by Goestools at commit `80ece1a`**" (or by SatDump at the
commit given), never an authoritative parameter: task 076 confirms each one against the official
GOES-R documentation ([open questions](#open-questions-for-task-076)).

## References studied

| Reference | Repository and branch | Commit | Commit date | Read on |
|---|---|---|---|---|
| Goestools fork (mandatory reference) | `github.com/lxdengar/goestools`, `main` | `80ece1a7ab8a93fb5dfa50d47387ae7c4a8f2a73` | 2024-02-10 | 2026-11-12 |
| Goestools upstream | `github.com/pietern/goestools`, `main` | `80ece1a7ab8a93fb5dfa50d47387ae7c4a8f2a73` | 2024-02-10 | 2026-11-12 |
| Goestools fork, side branch | `lxdengar/goestools`, `modern-wsl-build` | `46ab2229815fa721cfef37e74e1aedc945da6bee` | 2026-06-21 | 2026-11-12 |
| SatDump | `github.com/SatDump/SatDump`, default branch (sparse: `plugins/goes_support`, `resources/pipelines/GOES.json`) | `9fee0793c7d42bea2d401d330422e18c33c126fa` | 2026-10-22 | 2026-11-12 |

**Fork and upstream.** The `main` branches of the fork and of upstream are the same commit: for the
GOES-R HRIT chain there is no difference. The fork's `modern-wsl-build` branch (14 commits, May–June
2026) changes the build (CMake, libaec errors on older Raspberry Pi OS, Docker), documentation,
`goesproc` logging and readability of its output, adds systemd unit examples, a product catalog
script, a statistics subscriber script and a Qt station front end. None of it changes demodulation,
decoding, packet assembly or product decoding; the analysis below is valid for both. The useful
inputs from that branch are operational: logging fields of `goesproc` and the statistics a station
operator watches (taken into the feature list).

License: Goestools is **BSD-2-Clause** (copyright 2017 Pieter Noordhuis); SatDump is **GPL-3.0**
(`LICENSE` file, version 3). Consequences: [licenses](#dependencies-and-licenses).

## Architecture of Goestools

Three cooperating programs connected by nanomsg sockets (plus `goespackets` and `goesemwin` helpers):

```
SDR ─► goesrecv ─(VCDU packets, nanomsg PUB :5004)─► goeslrit ─► LRIT files on disk
                                                  └► goesproc ─► images, text, EMWIN on disk
         └─ statistics (nanomsg :6001/:6002, statsd), samples and soft bits (debug publishers)
```

SatWebReceiver replaces the process boundaries with one pipeline (`swr-pipeline` segments, bounded
queues of `swr-core`); the user never runs the programs separately (requirement). The data units at
the boundaries (soft bits, 892-byte VCDUs, LRIT files) stay the same, which keeps every stage
comparable with Goestools output (task 086).

## goesrecv

Origin: `src/goesrecv/`, `src/decoder/` at `80ece1a`.

### Algorithms

| Stage | What it does (own words) | Origin |
|---|---|---|
| Source | Airspy or RTL-SDR via their libraries, or samples from a nanomsg socket; delivers complex float blocks | `airspy_source.cc`, `rtlsdr_source.cc`, `nanomsg_source.cc` |
| AGC | Scales each sample by a gain; the gain follows the magnitude of the first sample of every group of four with a first-order loop (`alpha` 1e-4), clamped to [1e-6, 1e6] | `agc.cc` (NEON and scalar paths) |
| Carrier recovery | Second-order Costas loop for **BPSK**: rotates by the loop phase, phase error = I·Q clipped to [−1, 1] and averaged over four samples; proportional/integral gains from a loop bandwidth of 0.005 rad/sample and damping √2/2; frequency clamped to `max_deviation` (config, Hz) | `costas.cc` |
| Matched filter and decimation | Root-raised cosine, 31 taps, roll-off **0.5**, taps normalized to unit sum; also performs the integer `decimation` of the configuration | `rrc.cc` |
| Symbol timing | Mueller & Müller timing error detector on complex samples with an 8-tap MMSE fractional interpolator (128 phases, table generated from GNU Radio's interpolator design), second-order loop (bandwidth 1e-3, damping √2/2), `omega` limited to ±0.2 % of samples per symbol and wrapped at the limits; one sample per iteration | `clock_recovery.cc`, `support/generate_interpolator_taps.py` |
| Quantization | Real part of each symbol × 127 → signed 8-bit soft bit | `quantize.cc` |
| Frame synchronization | Correlates the soft-bit stream with the convolutionally encoded sync word in four variants (HRIT/LRIT × 0°/180°); without lock searches the whole buffer, with lock keeps the frame position; the variant found also selects the symbol rate label | `packetizer.cc`, `correlator.cc`, `compute_sync_words.cc` |
| Viterbi | Rate 1/2, constraint length 7, polynomials 0x4F and 0x6D, soft decision on 8-bit input, with a 32-bit prelude of the previous frame for decoder warm-up; corrected bits counted by re-encoding | `viterbi.h` (libcorrect, SSE variant on x86) |
| Differential decoding | **NRZ-M** decoding of the decoded bits for HRIT (`in[i] = o[i+1] ⊕ o[i]`); LRIT 180° frames are inverted instead | `packetizer.cc` |
| De-randomization | XOR with the CCSDS pseudo-random sequence over the 1020 bytes after the sync word | `derandomizer.cc` |
| Reed-Solomon | RS(255,223), interleaving depth 4, CCSDS primitive polynomial, first consecutive root 112, root spacing 11, 32 parity bytes; symbols converted from the dual basis to the conventional basis (CCSDS 101.0-B-6 Annex A table) before libcorrect, back after | `reed_solomon.cc` |
| Lock | A frame is "locked" while Reed-Solomon corrects it; a failure drops the lock and the next frame searches again | `packetizer.cc` |

Constants used by Goestools at `80ece1a`: HRIT symbol rate 927 000 symbols/s, LRIT 293 883; frame
8192 bits (1024 bytes) including the 32-bit sync word; VCDU output 892 bytes (1020 − 128 parity).

### Formats

- **Input:** device samples (Airspy float IQ, RTL-SDR 8-bit IQ converted to float) or float IQ from a
  nanomsg socket. Configuration in TOML (`etc/goesrecv.conf`): `[demodulator]` (`mode` `hrit`/`lrit`,
  `source`, `decimation`), `[airspy]`/`[rtlsdr]` (`frequency`, `sample_rate`, `gain` — Airspy
  linearity index, default 18; RTL-SDR gain default 30; `bias_tee`; RTL `device_index`), `[nanomsg]`,
  `[agc]` (`min`, `max`), `[costas]` (`max_deviation`, example 200 kHz), and one sample publisher per
  stage (`bind`, `send_buffer`), `[quantization.soft_bit_publisher]`, `[decoder.packet_publisher]`,
  `[demodulator.stats_publisher]`, `[decoder.stats_publisher]`, `[monitor] statsd_address`.
- **Command line:** `--config`, `--verbose`, `--interval` (seconds between `--verbose` prints,
  default 1), `--help`, `--version`.
- **Output:** 892-byte VCDUs on a nanomsg PUB socket (example port 5004); demodulator statistics JSON
  (`timestamp`, `gain`, `frequency` in Hz, `omega`) and decoder statistics JSON (`timestamp`,
  `skipped_symbols`, `viterbi_errors`, `reed_solomon_errors`, `ok`) per frame; statsd gauges.

### Data structures

Complex float sample vectors and 8-bit soft-bit vectors, recycled between stages through a queue
that swaps read and write buffers; a fixed 892-byte array per VCDU; packetizer details (skipped
symbols, Viterbi bits corrected, RS bytes corrected or −1, ok, symbol position and relative time).

### Protocol layers implemented

Physical (BPSK demodulation, timing) → channel coding (sync, Viterbi, NRZ-M, de-randomization,
Reed-Solomon) → output of CCSDS transfer frames (VCDUs). Nothing above the VCDU.

### Processing flow, threading, buffering, statistics

- Threads: the device library's thread (source), one **demodulator** thread running AGC → Costas →
  RRC → clock recovery → quantization in turn on each block, one **decoder** thread (packetizer),
  one monitor thread.
- Queues: capacity 4 after the source, 2 between the other stages; they **block** the producer when
  full (mutex and condition variable). A slow demodulator therefore stalls the SDR callback.
- Statistics: per block (demodulator) and per frame (decoder), published as JSON and to statsd.

### Features

HRIT and LRIT downlinks; Airspy (R2 and Mini, through libairspy), RTL-SDR, network sample input;
Bias-T; integer decimation before timing recovery; statistics publishing (JSON, statsd); debug
publishers of samples after every stage and of soft bits; a `benchmark` tool for the DSP stages; a
`packetdump` tool.

## goeslrit

Origin: `src/goeslrit/`, `src/assembler/`, `src/lrit/` at `80ece1a`.

### Algorithms

- **Virtual channel demultiplexing:** reads the VCDU header (spacecraft, virtual channel id, 24-bit
  counter); a counter gap aborts the transport PDU in progress on that channel.
- **M_PDU to transport PDU:** the first header pointer locates the start of the first packet in the
  VCDU data zone (2047: no packet starts here); packets spanning VCDUs are joined; fill packets (APID
  2047) are ignored, with a tolerance for a 6-byte fill packet at the VCDU boundary seen on GOES-16.
- **CRC:** each transport PDU's last two bytes are a CRC-16 (CCITT table, polynomial 0x1021); a bad
  CRC clears the state of that APID.
- **Session PDU (file) assembly:** per APID, transport PDUs (first, continuation, last, standalone
  by sequence flags and counter) are concatenated into an LRIT file; Goestools skips the first 10
  bytes of the first PDU (its comment calls them garbage; their meaning is open question 6) and the
  last 2 bytes (CRC) of every PDU. For a Rice-compressed image (NOAA Rice
  compression record, header type 131), each packet is decompressed with libaec (CCSDS 121.0, the
  `szip` interface) using the record's flags and pixels per block and the image structure's bits per
  pixel and columns.
- **Recovery of incomplete files:** when packets of a line-by-line image are missing after its header
  arrived, the missing lines are synthesized (repeat of the last line, or black if none) when the
  number of pixels is known; otherwise the file is dropped.
- **LRIT header parsing:** primary (0), image structure (1), image navigation (2), image data
  function (3), annotation (4), time stamp (5), ancillary text (6), key (7), segment identification
  (128), NOAA LRIT (129), header structure record (130), Rice compression (131), DCS file name (132).

### Formats

- **Input:** VCDUs from `goesrecv` (`--subscribe <nanomsg address>`) or files of recorded packets
  given as arguments.
- **Options:** `--subscribe`, `--dry-run`, `--out` (directory), `--all`, `--images`, `--messages`,
  `--text`, `--dcs`, `--emwin`, `--vcid` (repeatable filter), `--help`, `--version`.
- **Output:** one `.lrit` file per session PDU, named from the annotation header text (a segment
  suffix is inserted when segments share one annotation), under the output directory; selection by
  product kind.

### Data structures, protocol, flow

Per-virtual-channel state (last counter, pending transport PDU); per-APID map of session PDUs in
progress; the LRIT file as a byte buffer with a header map (type → offset). Layers: CCSDS AOS VCDU →
M_PDU → CCSDS source packet (transport PDU) → session PDU / LRIT file. Single thread per program.

### Features

Virtual channel filtering; product selection; Rice decompression; recovery of line-by-line images;
dry run; `lritdump` and `areadump` tools; `goespackets` (record or forward VCDUs, `--record`,
`--filename`, `--vcid`, `--publish`) and `goesemwin` (EMWIN from the QBT stream: `--subscribe`,
`--mode`, `--out`).

## goesproc

Origin: `src/goesproc/` at `80ece1a`.

### Algorithms

- **Product routing:** each LRIT file goes to the handlers of the configuration whose `type` and
  `origin` match: image handlers for GOES-R (`goes16`–`goes19`, product id 16–19 of the NOAA LRIT
  header), GOES-N (`goes13`, `goes15`), Himawari-8 (relayed) and NWS images; text handlers (`nws`,
  `other` — administrative messages); EMWIN; DCS is accepted in the configuration but not implemented
  (`TODO` in `goesproc.cc`).
- **GOES-R images:** ABI products are segmented; segments are keyed and joined until complete
  (or flushed); filtering by product, region (`fd`, `m1`, `m2`, …) and channel (`ch01`…`ch16`).
- **Radiometry and enhancement:** the image data function header gives a pixel → value table; lookup
  tables (`lut`), gradients (`gradient`, in RGB or HSV) and false color (two channels through a 2-D
  lookup table, example `ch02` + `ch13`).
- **Geometry:** crop by pixel bounds, remap, map overlays drawn from point lists projected with
  PROJ's legacy `pj_init` interface (projection parameters from the image navigation header).
- **Output:** images written with OpenCV (`format`: `png` or `jpg` in the examples), optional JSON
  side file (`json`); text and EMWIN products written as files (EMWIN ZIP members extracted with an
  own ZIP reader on zlib).
- **File naming:** templates with fields `{time:<strftime>}`, `{region:short|lower}`,
  `{channel:short}`, `{filename}`, `{awips:nnn}{awips:xxx}` (NWS products), directory templates of the
  same form.

### Formats

- **Input:** `--mode packet` (VCDU stream from `--subscribe` or files, implies assembly like
  `goeslrit`) or `--mode lrit` (LRIT files found with the glob `*.lrit*` in a directory, sorted by
  time).
- **Options:** `--config`, `--mode`, `--subscribe`, `--force` (overwrite), `--out`, `--help`,
  `--version`.
- **Configuration:** TOML, one `[[handler]]` per output: `type`, `origin`, `directory`, `filename`,
  `format`, `json`, `products`, `regions`, `channels`, `crop`, `remap`, `lut`, `gradient`, `map`
  (`path`, `color`), `interpolation`, `units`; examples in `etc/goesproc.conf`,
  `share/goesproc-goesr.conf.in`.

### Data structures, flow

LRIT files as shared buffers; per-handler maps of segmented products in progress; OpenCV matrices
for images. Single thread; the file writer creates directories and skips existing files unless
`--force`.

### Features

All of the above, plus GOES-N and Himawari-8 relayed imagery, NWS imagery and text with AWIPS names,
administrative text, EMWIN, the false-color composite and map overlays.

## SatDump comparison (GOES-R HRIT)

Origin: `resources/pipelines/GOES.json` (pipeline `goes_hrit`) and `plugins/goes_support/goes/hrit/`
at `9fee079`.

- **Demodulation** is a generic PSK demodulator module configured for BPSK, 927 000 symbols/s, RRC
  roll-off 0.5 (the same value as Goestools), PLL bandwidth 0.02, and **resampling to at most 3
  samples per symbol** before the loops (`max_sps` 3, default input 6 MS/s). Goestools only decimates
  by an integer; running the loops at a bounded samples-per-symbol is the better choice for cost and
  loop behavior and matches the resampler planner of task 063.
- **Decoding** is one concatenated CCSDS decoder module with parameters for NRZ-M, de-randomization,
  RS(255,223) depth 4 with "use check", and a Viterbi **BER threshold** (0.30) with an out-of-sync
  count (20 frames): lock is decided from the decoder's measured BER instead of only from
  Reed-Solomon success. This gives earlier lock/unlock decisions and a quality metric (BER) that
  Goestools does not report; SatWebReceiver adopts the idea (BER and lock state as quality
  indicators, task 055/079).
- **Products** (`goes_lrit_data_decoder`): the same LRIT layer with options to **fill missing lines**
  (`fill_missing`, off by default), parse DCS into JSON (`parse_dcs`), write the raw LRIT files
  (`write_lrit`), EMWIN as NWS files or text (`write_emwin_nws`, `write_emwin_text`), and track DCS
  addresses. Rice decompression with fixed 16 pixels per block and the MSB/NN/K13/RAW options taken
  from the compression record. DCS decoding exists in SatDump and is a TODO in Goestools.
- **Architecture:** one process with modules connected by files or streams; GPL-3.0; heavy
  dependency set (VOLK, FFTW3, libpng, …) that SatWebReceiver does not need.

Technically better in SatDump: bounded samples per symbol, BER-based lock, DCS decoding, explicit
fill option. Better in Goestools: small, readable stages and a clean VCDU boundary between decoding
and file assembly, well suited to comparison tests. SatWebReceiver takes Goestools' structure and
SatDump's three improvements.

## Component decisions

Criteria applied to every row: license compatibility with GPL-3.0-or-later; memory safety (no new C
or C++ in the processing path unless a measured gain); expected cost on a Raspberry Pi 3; build on
Linux ARM64, Linux x86_64 and Windows x86_64; maintenance; testability. "Reimplement in Rust" means a
new implementation from the documented algorithm (task 076 for parameters), validated against
Goestools output (task 086), with no line of code copied.

| Component | Decision | Reason | License consequence | Target crate | Task |
|---|---|---|---|---|---|
| SDR sources (Airspy, RTL-SDR, nanomsg input) | Replace with a technically superior alternative | SDR-HAL drivers already exist (tasks 041, 042) with non-blocking acquisition; network sample input is replaced by IQ recording and playback (tasks 064, 065). First implementation: the SDR-HAL; no later replacement planned | None (own code; libairspy/librtlsdr already inventoried) | `swr-sdr-hal`, `swr-device` | 041, 056, 065 |
| Blocking inter-stage queues | Replace with a technically superior alternative | Goestools blocks the SDR callback when the demodulator is late; the project rule is that acquisition never waits (bounded lossy queues, task 058) | None | `swr-core` | 058, 067 |
| Integer decimation | Replace with a technically superior alternative | Rate planner to a fixed samples-per-symbol (task 063), as SatDump does; first implementation is the planner | None | `swr-dsp` | 063, 078 |
| AGC | Reimplement in Rust | Simple first-order loop; needs to be block-based and vectorized for ARM64 | None | `swr-plugin-goes-hrit` (demodulator, on `swr-dsp` blocks) | 078 |
| Costas loop (BPSK) | Reimplement in Rust | Core of carrier recovery; parameters from task 076; frequency correction helpers exist (task 061) | None | `swr-plugin-goes-hrit` (demodulator) | 078 |
| RRC matched filter | Reimplement in Rust | Design and filters exist (task 062, `root_raised_cosine`, `Fir`/`FftFir`); roll-off confirmed by task 076 | None | `swr-dsp` (design and filter), used by `swr-plugin-goes-hrit` | 078 |
| Symbol timing (M&M + MMSE interpolator) | Reimplement in Rust | Reimplemented from the published algorithm; the interpolator table is designed by the project (no copy of the GNU Radio table, although GPL-3.0-or-later would be compatible) | None | `swr-plugin-goes-hrit` (demodulator) | 078 |
| Soft-bit quantization | Reimplement in Rust | Trivial; the scaling must match the Viterbi input of task 080 | None | `swr-plugin-goes-hrit` (demodulator) | 078 |
| Frame synchronization (correlator, phase variants) | Reimplement in Rust | Correlation against the encoded sync word, BPSK phase ambiguity handled; adds SatDump's lock hysteresis | None | `swr-decoder` (shared CCSDS layers) | 079 |
| Viterbi (r = 1/2, K = 7) | Reimplement in Rust | A safe, SIMD-friendly Rust decoder avoids a C dependency on three targets; libcorrect (BSD-3-Clause) is the **fallback** to integrate through a native library if the Rust decoder misses the Raspberry Pi 3 budget. **Applied by task 080**: Rust decoder, 5.5 % of one core of the development computer at 927 000 symbols/s; the Raspberry Pi measurement belongs to Phase 13 (tasks 127–129, 132) | None (no library, no copied code) | `swr-decoder` | 080 |
| NRZ-M decoding, de-randomization | Reimplement in Rust | A few lines each; sequence generated from its polynomial. **Applied by task 080** | None | `swr-decoder` | 080 |
| Reed-Solomon (255,223) I=4, dual basis | Reimplement in Rust | Same reasoning as Viterbi; the dual-basis conversion is computed from the definition of a dual basis (the CCSDS document was not obtained; the basis was identified on the recordings, [goes-hrit.md](goes-hrit.md#channel-coding) HRIT-RS-09), not copied; libcorrect is the fallback. **Applied by task 080**, bit-exact against goesrecv | None | `swr-decoder` | 080 |
| VCDU demultiplexing, M_PDU, CRC-16 | Reimplement in Rust | Parsing code must be memory-safe and fuzzed (testing policy). **Applied by tasks 081 and 082**: the 44 files of the reference recording byte for byte | None | `swr-decoder` | 081, 082 |
| Transport and session PDU assembly | Reimplement in Rust | Same; adds the incomplete-file recovery as an option (SatDump's `fill_missing`). **Applied by task 083** (option `fill_missing`, off by default) | None | `swr-decoder` | 082, 083 |
| LRIT header parsing (types 0–7, 128–132) | Reimplement in Rust | Parser of over-the-air data: safe and fuzzed. **Applied by task 083** (types 0–7 in `swr-decoder`, 128–132 in the plugin) | None | `swr-plugin-goes-hrit` (LRIT layer) | 083 |
| Rice decompression (CCSDS 121.0) | Reimplement in Rust | Originally "integrate libaec through a native library" (BSD-2-Clause, the reference implementation), with a Rust replacement once a corpus proved bit-exact output. Task 083 could not apply it: the binding found (`libaec-sys` 0.1.3) needs CMake and bindgen (libclang) on every build machine, and there was no compressed image. **Changed and applied by task 202** ([ADR-020](../architecture/decisions/ADR-020-rice-decoder-reimplementation.md)): decoder written from CCSDS 121.0 in `swr-decoder`, the GOES parameters in the plugin; bit-exact with goeslrit on the 34 decompressed files of task 200 (190 images decompressed, no failure) | None (no library, no copied code) | `swr-decoder` (decoder), `swr-plugin-goes-hrit` (parameters, recovery) | 202 |
| GOES-R image assembly (segments, products, regions, channels) | Reimplement in Rust | Business logic of the product model. **Applied by task 085** in the plugin (segment grouping is protocol-specific): region, channel, product and time from the documented header fields ([lrit.md](lrit.md#image-products)); pixel-identical to goesproc on the four images of task 200 once goesproc's fixed edge mapping is applied | None | `swr-plugin-goes-hrit` | 085 |
| Radiometry, LUT, gradients, false color | Reimplement in Rust | Image operations on 8/10-bit data; no OpenCV. Task 085 stores the image data function verbatim and applies nothing | None | `swr-image-proc` | Phase 10 (M6) |
| Map overlays (PROJ) | Replace with a technically superior alternative | GEOS projection is a closed formula; first implementation computes it in Rust without PROJ; PROJ (MIT) only if other projections are needed later | None | `swr-image-proc` | deferred (M6) |
| Image writing (OpenCV) | Replace with a technically superior alternative | OpenCV is a large C++ dependency for PNG/JPEG writing. **Applied by task 085**: a grayscale PNG writer of the project (`src/png.rs`) over `miniz_oxide`, already a dependency; the `png` and `image` crates were evaluated and not adopted ([dependencies.md](../development/dependencies.md)) | `miniz_oxide` 0.9.1 (already used) | `swr-plugin-goes-hrit` | 085 |
| ZIP extraction (EMWIN, zlib) | Reimplement in Rust | EMWIN ZIP members are small; task 084: own ZIP reader (structure, limits, CRC-32) on `miniz_oxide` for raw DEFLATE (no zlib C dependency) | `miniz_oxide` 0.9.1 (MIT OR Zlib OR Apache-2.0), [dependencies.md](../development/dependencies.md) | `swr-plugin-goes-hrit` | 084 |
| EMWIN (QBT and HRIT EMWIN files) | Reimplement in Rust | Product logic; names per AWIPS | None | `swr-plugin-goes-hrit` | 084 |
| NWS text and administrative messages | Reimplement in Rust | Text products and messages | None | `swr-plugin-goes-hrit` | 169 |
| DCS | Reimplement in Rust (planned later) | Not implemented in Goestools; SatDump parses it; deferred | None | — | deferred (post-M1) |
| Statistics publishing (nanomsg JSON, statsd) | Replace with a technically superior alternative | Metrics registry and WebSocket channels of the project (tasks 066, 073, 025); statsd not needed | None | `swr-core`, `swr-api` | 066, 073, 168 |
| Debug sample and soft-bit publishers | Replace with a technically superior alternative | Spectrum/constellation taps and IQ recording (tasks 048, 064) | None | `swr-dsp` | 048, 064 |
| Configuration (TOML, tinytoml, nlohmann/json) | Replace with a technically superior alternative | The project configuration is JSON with schema validation (tasks 027, 028) and the pipeline/plugin managers | None | `swr-config` | 168 |
| File writer and naming templates | Reimplement in Rust | Atomic writes (temporary + rename) of the storage module; naming fields kept compatible for task 086 | None | `swr-storage`, `swr-plugin-goes-hrit` | 168 |
| Process split (`goesrecv`/`goeslrit`/`goesproc` over nanomsg) | Replace with a technically superior alternative | One pipeline with bounded queues (requirement: the user does not run programs separately) | None (nanomsg not used) | `swr-pipeline` | 067, 168 |

No component is **ported directly**: every Goestools component is either small enough to reimplement
from its documented algorithm, or a parser that must be memory-safe; the BSD-2-Clause license would
allow a port with its notice, so the decision is technical, not legal.

## Dependencies and licenses

| Dependency (Goestools) | Purpose | License | Linux ARM64 | Linux x86_64 | Windows x86_64 | SatWebReceiver |
|---|---|---|---|---|---|---|
| libcorrect (fork `pietern/libcorrect`) | Viterbi, Reed-Solomon | BSD-3-Clause | Builds from source (Goestools submodule) | Same | Not verified (CMake; MSVC untested) | Not used: task 080 implemented both in Rust; fallback only if the Raspberry Pi 3 budget is missed (task 132) |
| libaec | Rice decompression | BSD-2-Clause | Distribution package `libaec-dev` | Same | Builds with CMake (not verified here) | Not used: task 202 implemented the decoder in Rust ([ADR-020](../architecture/decisions/ADR-020-rice-decoder-reimplementation.md)) |
| nanomsg | Inter-process sockets | MIT | Package | Package | Not verified | Not used |
| tinytoml | TOML configuration | BSD-2-Clause | Header-only | Header-only | Header-only | Not used |
| nlohmann/json 3.2.0 | JSON | MIT | Header-only | Header-only | Header-only | Not used (serde) |
| OpenCV 4 | Image writing and processing | Apache-2.0 | Package | Package | Official prebuilt release (not verified here) | Not used |
| PROJ | Map projections | MIT | Package | Package | Not verified | Not used in the first implementation |
| zlib | ZIP members (own reader in `src/lib/zip.cc`) | Zlib | Package | Package | Not verified | Not used (Rust crate, task 084) |
| libairspy | Airspy source | BSD-3-Clause | Package | Package | Official build | Already used by `swr-sdr-hal` |
| librtlsdr | RTL-SDR source | GPL-2.0-or-later | Package | Package | Not verified | Task 040 |
| GNU Radio interpolator table (numbers in `clock_recovery.cc`, generator script in `support/`) | MMSE interpolator taps | GPL-3.0-or-later (GNU Radio) | — | — | — | Not copied: the project designs its own table |

Correction to the earlier survey ([../compliance/third-party.md](../compliance/third-party.md)):
`goesproc` reads ZIP files with its own reader over **zlib** (`src/lib/zip.cc`, linked with `z`), not
with libzip.

SatDump is GPL-3.0 as a whole (its `LICENSE`); porting its code would bind the combined work to
version 3 only, against the project's "or later" choice
([../architecture/decisions/ADR-007-project-license.md](../architecture/decisions/ADR-007-project-license.md)):
it is used as a source of ideas only.

## Feature parity list

Base of the compatibility matrix of task 086. Status: **planned** (task), **deferred** (reason), or
**not applicable** (reason). The result of the comparison of each feature with Goestools is in
[goes-hrit-compatibility.md](goes-hrit-compatibility.md#compatibility-matrix).

| Feature (program) | Status |
|---|---|
| HRIT demodulation, BPSK 927 kbaud (`goesrecv`) | Planned — 078 |
| LRIT downlink (`goesrecv` mode `lrit`) | Not applicable — GOES-R transmits HRIT; LRIT belongs to retired satellites |
| Airspy R2/Mini source with gain and Bias-T (`goesrecv`) | Planned — 041, 042, 044, 056 (done or in M1) |
| RTL-SDR source (`goesrecv`) | Planned — 040 |
| Network sample input (nanomsg) (`goesrecv`) | Not applicable — replaced by IQ playback (065) and remote operation (M4) |
| AGC, Costas, RRC, timing recovery (`goesrecv`) | Planned — 078 |
| Integer decimation option (`goesrecv`) | Planned differently — rate planner (063) |
| Frame sync with phase ambiguity, Viterbi, NRZ-M, de-randomization, RS (`goesrecv`) | Done — 079, 080 (stages), 168 (registered) |
| Demodulator statistics: gain, frequency, omega (`goesrecv`) | Planned — 066, 073, 166 |
| Decoder statistics: skipped symbols, Viterbi and RS corrections, ok (`goesrecv`) | Done — 079 (sync counters), 080 (correction statistics), 166 and 168 (dashboard measurements) |
| statsd export (`goesrecv`) | Deferred — no external metrics system in scope; the API exposes the metrics |
| Sample and soft-bit debug publishers (`goesrecv`) | Planned differently — taps (048) and recording (064) |
| `benchmark` and `packetdump` tools | Planned differently — benches per DSP block (tasks 047–063) and packet tests (081) |
| VCID demultiplexing and filter (`goeslrit`, `goespackets`) | Planned — 081 |
| Transport/session PDU assembly with CRC (`goeslrit`) | Planned — 082, 083 |
| Rice decompression (`goeslrit`) | Done — 202 (bit-exact with goeslrit on the reference images of task 200) |
| Recovery of incomplete line-by-line images (`goeslrit`) | Done — 083 (uncompressed), 202 (Rice-compressed: lost and undecodable packets become lines of fill); option `fill_missing`, like SatDump |
| Product selection: images, messages, text, DCS, EMWIN (`goeslrit`) | Partly done — 168 (`plugins.goesHritStoreLritFiles` keeps or drops the files with no handler); selection per kind not implemented |
| Raw `.lrit` file output (`goeslrit`) | Planned — 083 (optional, needed by task 086 comparisons) |
| Dry run (`goeslrit`) | Not applicable — configuration validation (028) covers it |
| Record/forward VCDUs (`goespackets`) | Deferred — IQ recording (064) is the replay format; VCDU recording reconsidered after 086 |
| EMWIN from the QBT stream (`goesemwin`) | Not applicable — QBT is the GOES-N EMWIN broadcast; GOES-R carries each EMWIN product as one LRIT file ([emwin.md](emwin.md), EMWIN-ID-01; task 084) |
| GOES-R image products: segments, regions, channels (`goesproc`) | Done — 085 (incomplete images are delivered filled and marked, where goesproc drops them) |
| Image data function, LUT, gradients (`goesproc`) | Partly done — 085 stores the image data function verbatim; applying it (task 244), LUT and gradients (task 103): M6 |
| False color composite (`goesproc`) | Planned — M6 (Phase 10, tasks 103, 105, 247; automatic production task 249; reference [goes-imagery-enhancements.md](goes-imagery-enhancements.md)) |
| Crop and remap (`goesproc`) | Deferred — M6 (image enhancement) |
| Map overlays (`goesproc`) | Planned — M6 (task 246, native projection; the navigation of task 245 is done) |
| PNG/JPEG output, JSON side file (`goesproc`) | Done — 085: lossless PNG at the bit depth transmitted and the product record in place of the JSON side file; no JPEG (lossy) |
| NWS text with AWIPS names (`goesproc`) | Done — 169 (text, GTS and administrative messages; verified on synthetic files, the recording has none); NWS images are image files, task 085 (delivered as the GIF received) |
| Administrative messages (`goesproc` `other`) | Done — 169 (`text-admin`); checked on a real message by task 210 (goesproc skips it: no time in its annotation) |
| EMWIN products (`goesproc`) | Planned — 084 |
| GOES-N and Himawari-8 relayed imagery (`goesproc`) | Deferred — not part of GOES-R HRIT M1 scope; revisited with the satellite profiles |
| DCS (Goestools TODO; SatDump parses) | Deferred — post-M1 |
| Naming templates (`goesproc`) | Not done — 168 stores EMWIN products under goesproc's names in the fixed layout of `swr-storage`; templates are left to the Storage Manager (087) if 086 needs them |
| `--force` overwrite (`goesproc`) | Planned differently — storage policy (087) |
| `lrit` mode: process a directory of LRIT files (`goesproc`) | Not done — not part of 168 as executed; no task holds it yet |

## Product inventory

| Product | Carried as | Handled by |
|---|---|---|
| ABI imagery, full disk and mesoscale regions, channels 1–16 (segmented, Rice) | LRIT image files, NOAA product ids of the satellites | Task 085 (`image-abi`) |
| False-color composite (derived) | Not transmitted: Goestools' `goesproc-goesr.conf` builds `fc` from channel 02 (contrast curve) and channel 13 (colour table) and draws borders | Phase 10 (tasks 103 LUT, 104 RGB composition, 105 false colour; produced automatically by task 249): composition is enhancement, out of task 085 and out of M3; the interface shows it as `Not Implemented` (task 242) |
| EMWIN (text and graphics, ZIP members) | LRIT files of the EMWIN virtual channel; QBT stream | Task 084 |
| NWS text products (AWIPS-named) | LRIT text files | Task 169 (`text-nws`) |
| NWS images (charts) | LRIT image files of origin NWS | Task 085 (`image-nws`, the GIF data field as received; an image file, file type 0, listed under task 169 before task 083 fixed the classification) |
| Administrative messages (plain text) | LRIT text files | Task 169 (`text-admin`); GTS messages: `text-gts` |
| DCS data | LRIT DCS files (header type 132) | Decoding deferred (post-M1); task 169 delivers the files raw as `unhandled-dcs`, `Not Implemented` |
| GOES-N / Himawari-8 relayed images | LRIT image files | Deferred |
| Fill packets (APID 2047) | Transport layer | Dropped (082) |

## Open questions for task 076

Closed by task 076 (2026-11-12) in [goes-hrit.md](goes-hrit.md) and [lrit.md](lrit.md): questions 1
(rate 927 ksps confirmed; roll-off official 0.3 vs 0.5, divergence D1), 2 (polynomials from the NOAA
LRIT document; NRZ-M placement still open, O2), 3 and 4 (parameters confirmed; dual basis open, O3),
5 (VCDU header and the OSPO virtual channel list), 6 (the 10 bytes are the transport header; record 129
and 131 layouts), 7 (Rice record fields; flag bits open, O11). Questions 8 and 9 stay open (O5, O12).
Original text:

1. HRIT symbol rate (927 000 in Goestools) and its tolerance; RRC roll-off (0.5 in both references) —
   confirm in the GOES-R HRIT/EMWIN specification (NOAA, "GOES-R Series HRIT/EMWIN" documentation;
   CCSDS 131.0-B for the coding layers).
2. Convolutional code polynomials (0x4F/0x6D as used with libcorrect's bit order), sync word value
   and the NRZ-M placement (after Viterbi in Goestools) — CCSDS 131.0-B and the GOES-R HRIT spec.
3. Reed-Solomon parameters: first consecutive root 112, spacing 11, dual basis, interleaving 4 —
   CCSDS 131.0-B-3 section 4 and CCSDS 101.0-B-6 Annex A.
4. Pseudo-random sequence polynomial and its start position — CCSDS 131.0-B.
5. VCDU header fields, virtual channel assignments for GOES-R HRIT (image, EMWIN, admin, DCS) — GOES-R
   HRIT/EMWIN specification.
6. Source packet secondary header (the 10 bytes Goestools skips) and the NOAA LRIT header (129)
   fields — "LRIT Mission Specific Implementation" (NOAA, 5_LRIT_Mission-data) and the GOES-R LRIT/HRIT
   product user guide.
7. Rice compression record (131) fields and the libaec option mapping (pixels per block 16 in SatDump)
   — CCSDS 121.0-B and the NOAA record definition.
8. The 6-byte fill packet at the VCDU boundary seen on GOES-16: is it still present on GOES-18/19? To
   verify with the reference recordings of task 077.
9. Product ids per satellite (16–19) and region/channel naming — satellite profiles (task 167).

## Note on the reference recordings

The repository already contains `capture-goes19.sh`, a script that records GOES-19 IQ with an
Airspy Mini at 3 MS/s together with `goesrecv` statistics and `goesproc` output; those recordings
are the input of tasks 077 and 086.

## Reference runs of task 200

Goestools `80ece1a` was built again (WSL2, Ubuntu 26.04, gcc 15.2; CMake 4 needs
`-DCMAKE_POLICY_VERSION_MINIMUM=3.5`) to process the 40-minute VCDU capture of 2026-11-14.
Findings from the source and the runs, recorded so they are not re-derived:

- GOES-18 and GOES-19 need no code change: `goesproc.cc` and `handler_goesr.cc` accept the `goes18` and
  `goes19` image origins. Only the stock `goesproc-goesr.conf` lacks handlers for them; the repository
  keeps its own [goesproc-capture200.conf](../../tests/data/goes-hrit/tools/goesproc-capture200.conf),
  the stock "store all products" handler repeated for both.
- The `emwin` handler writes the TXT of every text bulletin and takes only `directory` and `filename`;
  there is no `exclude_txt` option. The `text` handler (origins `nws` and `other`) accepts only files of
  file type 2 and product id 1 (the GOES-N text stream), so it writes nothing from the GOES-R stream.
- The VCDU `spacecraft_id` is 0 for every frame, GOES-18 images included; they are told apart by `G18` in
  the LRIT file names. GOES-19 HRIT relays GOES-18 products.
- Of 1 721 LRIT files: 912 EMWIN (file type 2, product id 9), 613 DCS (type 130, product id 8), 190 ABI
  images, 6 NWS images (type 0, product id 6). No GTS, NWS text or administrative file.
- A segmented image is written only when every segment is present: a full disk with two of 16 segments
  removed gives no image (`goesproc -m lrit`), and the same image from the VCDUs and from the LRIT
  files alone is byte-identical.

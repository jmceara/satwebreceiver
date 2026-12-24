# Reference data

Format and organization of IQ recordings and reference data sets. Decision:
[ADR-014](../architecture/decisions/ADR-014-reference-data-format.md). Policy and test levels:
[testing.md](testing.md#reference-data).

## IQ recordings (SigMF)

A recording is a pair `<name>.sigmf-meta` + `<name>.sigmf-data` (SigMF v1.2.6, source
<https://sigmf.org/index.html>, read on 2026-11-10). The data file holds interleaved I/Q samples in
the driver's native format; nothing is converted when recording.

| Device | `core:datatype` |
|---|---|
| RTL-SDR | `cu8` |
| Airspy, Airspy Mini | `ci16_le` |
| PlutoSDR | `ci16_le` (12-bit samples in 16-bit containers) |
| Simulated driver, synthetic data | any of the above, or `cf32_le` |

Fields the project requires in every recording (SigMF itself requires only `core:datatype` and
`core:version` globally and `core:sample_start` per capture):

| Object | Field | Content |
|---|---|---|
| global | `core:datatype`, `core:version`, `core:sample_rate` | Format, SigMF version, rate in Hz |
| global | `core:sha512` | Hash of the data file |
| global | `core:hw`, `core:recorder` | Device model and serial; `SatWebReceiver <version>` |
| global | `core:extensions` | `[{"name": "swr", "version": "1.0.0", "optional": true}]` |
| capture | `core:sample_start`, `core:frequency`, `core:datetime` | First sample, center frequency in Hz, RFC 3339 UTC (`Z`) |
| capture | `swr:gain` | Gain settings as reported by the driver (object, device-specific keys) |
| capture | `swr:bias_tee` | `true`, `false` or absent when unsupported |
| annotation | `core:sample_start`, `core:sample_count`, `core:label` = `swr:sample-loss` | Sample loss detected during the recording |

Fields the recorder of the application adds (task 064, [swr-dsp](../modules/swr-dsp.md#iq-recording)):

| Object | Field | Content |
|---|---|---|
| global | `swr:device`, `swr:started` | Device identifier; start of the recording, RFC 3339 UTC |
| global | `swr:state` | `recording` (written at start, still there after a crash) or `complete` (finalized, with `core:sha512`) |
| global | `swr:stop_reason`, `swr:samples` | Why it ended (`requested`, `shutdown`, `size_limit`, `duration_limit`, `low_space`, `source_ended`, `format_changed`, `rate_changed`, `write_failed`); samples written |
| global | `swr:annotations_dropped`, `swr:captures_dropped` | Losses and retunes beyond the 10 000 annotations and 1 000 captures kept, when any |
| annotation | `core:sample_count` = 1, `swr:cause`, `swr:lost_blocks`, `swr:lost_samples_estimate` | The loss marker sits on the first sample after the gap; `queue` (the recorder's queue overflowed) or `acquisition` (lost before the recorder); counts when known |

A new capture starts at each change of center frequency. `swr:` fields are optional for third-party readers. Recordings from other tools are accepted when
the SigMF-required fields and `core:sample_rate` are present.

## Playback

Recordings are played by the IQ file source of the SDR-HAL (task 065,
[swr-sdr-hal](../modules/swr-sdr-hal.md#iq-file-source)): every `.sigmf-meta`/`.sigmf-data` pair of the
`recordings` and `playback` directories of the data directory is a device `file:sn:<name>`, with the
recorded frequency, rate and format, real-time or `fast` pacing and an optional loop; each `swr:sample-loss`
annotation is replayed as a discontinuity. Accepted datatypes: `cu8`, `ci16_le`, `cf32_le`.

**External raw files** (third-party recordings without SigMF metadata): interleaved I/Q, `cu8`
(offset binary), `cs16` (signed 16-bit little-endian) or `cf32` (32-bit float little-endian), with their
format, sample rate and center frequency given explicitly (`RawFile` of the file source). They are declared
in the `sdr.playbackFiles` option of `satwebreceiver.json` (task 198,
[configuration](../operations/configuration.md#raw-playback-files)), which can also be edited on the
Configuration page; the file must lie in the `recordings` or `playback` folder. A raw file can still be
played without the option by writing a minimal `.sigmf-meta` next to it (renamed `.sigmf-data`) with
`core:datatype`, `core:sample_rate` and a capture's `core:frequency`.

## Reference data sets

```
tests/data/<protocol>/      one folder per protocol (goes-hrit), with the catalogue README.md
  tools/                    derivation and reference-generation scripts, outside the build
  <set-id>/                 lowercase, hyphen-separated (e.g. goes19-hrit-iq-nominal)
    manifest.json
    input/                  small inputs kept in Git (packets, frames, LRIT/HRIT files, .sigmf-meta)
    expected/               expected results kept in Git
    external/               large files fetched locally; ignored by Git
```

Catalogues: [GOES HRIT](../../tests/data/goes-hrit/README.md) (tasks 077 and 200),
[Meteor-M LRPT](../../tests/data/meteor-lrpt/README.md) (task 288),
[HimawariCast](../../tests/data/himawaricast/README.md) (task 368).

`manifest.json` (`format_version` 1):

```json
{
  "format_version": 1,
  "id": "goes19-hrit-short",
  "description": "GOES-19 HRIT, 30 s, clean signal",
  "category": "nominal",
  "origin": { "kind": "recorded", "station": "…", "equipment": "Airspy Mini", "date": "2026-…" },
  "redistribution": "CC-BY-4.0",
  "tasks": ["078", "079"],
  "inputs": [
    { "path": "external/goes19-hrit-short.sigmf-data", "size": 123456789,
      "sha256": "…", "location": "where the file is obtained" },
    { "path": "input/goes19-hrit-short.sigmf-meta", "size": 1033, "sha256": "…" }
  ],
  "expected": [
    { "path": "expected/vcid-20.raw", "size": 53520, "kind": "exact", "sha256": "…" },
    { "path": "output/lrit/file.lrit", "kind": "exact", "sha256": "…" },
    { "metric": "frames_ok", "kind": "bounds", "min": 1490, "reference_value": 1505 },
    { "kind": "reference", "set": "goes19-hrit-short-vcdu" }
  ],
  "reference": { "tool": "Goestools", "commit": "…", "configuration": "…", "platform": "…",
                 "date": "…" }
}
```

| Field | Rule |
|---|---|
| `category` | `nominal`, `degraded` (low SNR), `incomplete` (cut transmission) or `error-case` (corrupted input) |
| `origin.kind` | `recorded` (`station`, `equipment`, `date`), `synthetic` (`generator`, `seed`), `third-party` (`source` URL, `license`) or `derived` (`from`: the set it was made from, `procedure`: the command with its arguments and seed); `origin.tools` lists the scripts used, relative to the protocol folder |
| `redistribution` | SPDX identifier or `not-redistributable`; a non-redistributable input is always external |
| `tasks` | Task numbers that consume the set (the catalogue repeats them) |
| `inputs[]` | `path` under `input/` (kept in Git) or `external/` (then with `location`), `size` and `sha256`, mandatory for every file and verified before the test uses it |
| `expected[].kind` | `exact`: SHA-256 of an output, stored under `expected/` (with `size`) or named `output/…` and identified by its hash only; `bounds`: `min` and/or `max` of a named metric, optionally with the `reference_value` the independent reference produced; `reference`: a file under `expected/`, or another `set`, produced by the independent reference for comparison, whose tolerance the consuming task defines |
| `reference` | When the expected results come from an independent tool: `tool`, `commit`, `configuration`, `platform` and `date` |
| `satellite`, `signal`, `notes` | Optional: satellite, `frequency_hz`, `sample_rate`, `format` of an IQ set; free remarks |

Minimum content of a set: manifest, at least one input, at least one expected result, origin and
redistribution. A set is never modified in place once used by a test: a correction creates a new set
id, so earlier results stay comparable. `crates/app/tests/reference_data.rs` checks every manifest,
the files kept in Git and the catalogue of every protocol folder on every test run.

## Large files

- IQ recordings are never committed (`.gitignore` excludes `*.sigmf-data`, `*.cu8`, `*.cs16`,
  `*.cf32`, `*.iq`). Tests generate small synthetic IQ at run time instead of storing it.
- A large file lives under `tests/data/<protocol>/<set-id>/external/` on the developer's machine,
  or in the directory named by the `SWR_REFERENCE_DATA` environment variable (same
  `<set-id>/external/` layout).
- Before use, the test checks size and SHA-256 against the manifest and fails with the expected and
  actual values when they differ. An absent file fails the test with `Not executed: <reason>`: it
  never passes silently.
- Hosting location (download URL): **not decided**. The GOES HRIT recordings are kept by the project
  owner; the manifest `location` says where each file comes from, and derived external files are
  regenerated by the scripts of `tools/`.
- Tests that need external files follow the marking in
  [testing.md](testing.md#rust-test-conventions) and do not run in CI.

## Data shipped in the program

Data that the program itself needs is not reference data: it lives in the `data/` folder of its crate, is compiled in, and has its
origin and licence in [third-party.md](../compliance/third-party.md). A set made by a script names the script and the SHA-256 of its
sources, so it can be made again:

- `scripts/build-geocolor-assets.py SOURCE TARGET [--download]` makes the land mask and the twelve land tints of USRG GeoColor
  (4 396 714 octets) with numpy 2.3.2 and Pillow 12.3.0, in about four minutes. Without `--download` it uses only the files
  already in `SOURCE` (13 files) and no network; a file with another SHA-256 is refused. The same versions give the same octets. Test,
  on small files made on the spot: `python scripts/test_build_geocolor_assets.py`.

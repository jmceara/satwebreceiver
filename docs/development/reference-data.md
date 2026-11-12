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
tests/data/
  <set-id>/                 lowercase, hyphen-separated (e.g. goes19-hrit-short)
    manifest.json
    input/                  small inputs kept in Git (packets, frames, LRIT/HRIT files)
    expected/               expected results kept in Git
    external/               large files fetched locally; ignored by Git
```

`manifest.json` (`format_version` 1):

```json
{
  "format_version": 1,
  "id": "goes19-hrit-short",
  "description": "GOES-19 HRIT, 30 s, clean signal",
  "category": "nominal",
  "origin": { "kind": "recorded", "station": "…", "equipment": "Airspy Mini", "date": "2026-…" },
  "redistribution": "CC-BY-4.0",
  "inputs": [
    { "path": "external/goes19-hrit-short.sigmf-data", "size": 123456789,
      "sha256": "…", "location": "see task 077" },
    { "path": "external/goes19-hrit-short.sigmf-meta", "sha256": "…" }
  ],
  "expected": [
    { "path": "expected/vcid-60.bin", "kind": "exact", "sha256": "…" },
    { "metric": "frames_decoded", "kind": "bounds", "min": 1490 },
    { "metric": "reed_solomon_failures", "kind": "bounds", "max": 3 }
  ]
}
```

| Field | Rule |
|---|---|
| `category` | `nominal`, `degraded` (low SNR), `incomplete` (cut transmission) or `error-case` (corrupted input) |
| `origin.kind` | `recorded` (station and equipment), `synthetic` (generator and seed in `origin`) or `third-party` (source URL and its license) |
| `redistribution` | SPDX identifier or `not-redistributable`; a non-redistributable input is always external |
| `inputs[].sha256` | Mandatory for every file; verified before the test uses it |
| `expected[].kind` | `exact`: SHA-256 of the output; `bounds`: `min` and/or `max` of a named metric |

Minimum content of a set: manifest, at least one input, at least one expected result, origin and
redistribution. A set is never modified in place once used by a test: a correction creates a new set
id, so earlier results stay comparable.

## Large files

- IQ recordings are never committed (`.gitignore` excludes `*.sigmf-data`, `*.cu8`, `*.cs16`,
  `*.cf32`, `*.iq`). Tests generate small synthetic IQ at run time instead of storing it.
- A large file lives under `tests/data/<set-id>/external/` on the developer's machine, or in the
  directory named by the `SWR_REFERENCE_DATA` environment variable (same `<set-id>/` layout).
- Before use, the test helper checks size and SHA-256 against the manifest and fails with the
  expected and actual values when they differ.
- Hosting location (download URL) is an open item of task 077; until then the manifest
  `location` records where the file can be obtained.
- Tests that need external files follow the marking in
  [testing.md](testing.md#rust-test-conventions) and do not run in CI.

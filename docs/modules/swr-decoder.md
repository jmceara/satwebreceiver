# swr-decoder

Decoder Engine (`crates/swr-decoder`), layer 3 ([modules.md](../architecture/modules.md)). Requirements:
Frame Synchronization and Error Correction in [signal-processing.md](../requirements/signal-processing.md);
component decisions: [goestools-analysis.md](../protocols/goestools-analysis.md#component-decisions).

## Purpose and state

The channel layers shared by the protocol plugins, generic over their parameters: nothing here names a
protocol or holds a protocol value (the plugins pass them, each citing its source row). Delivered: frame
synchronization (task 079) and the encoders that tell what a marker looks like on the channel. Error
correction, frame headers and packets follow (tasks 080–083). Module state `Not Implemented` (`descriptor()`):
no decoder runs in the application until task 168 registers the GOES HRIT plugin.

## Layer and allowed dependencies

Layer 3. `swr-core` and the workspace `thiserror` (`swr-dsp` is allowed and not used yet); `proptest` in
tests only. Enforced by `crates/app/tests/dependency_direction.rs`.

## Encoders

`src/code.rs`, public module `swr_decoder::code`.

| Item | Meaning |
|---|---|
| `nrzm_encode(bits, initial)` | NRZ-M (differential) encoding `e[i] = e[i−1] ⊕ b[i]` from the state before the first bit |
| `ConvolutionalCode::new(K, polynomials, invert)` | Rate `1/n` (1 to 4 polynomials), constraint length 2–16. Polynomial bit `K−1` taps the newest input bit; outputs in polynomial order, each optionally inverted. `encode(bits, state)` from a register state (newest bit in bit 0) |

Used to compute markers (task 079); task 080 adds the decoders and tests them against these encoders.

## Frame synchronization

Task 079. `src/sync.rs`, public module `swr_decoder::sync`. Input: soft symbols (`i8`); output: frames of
`frame_symbols` soft symbols aligned on their marker, in the pattern's polarity.

| Item | Meaning |
|---|---|
| `SyncPattern::new(expected, offset)` | The marker as hard decisions (1 = negative soft symbol), at most 64 symbols (`MAX_PATTERN`), starting `offset` symbols after the frame start |
| `FrameSyncConfig` | `pattern`, `frame_symbols` (up to 2²⁰), `resolve_inversion` (the 180° ambiguity), `search_threshold`, `track_threshold` (≥ search), `confirm` 1–4, `tolerate` 0–64, `slip_window` 0–64 |
| `FrameSync::new(&config)` | Allocates its buffer, about `(confirm + 2)` frames; nothing allocates afterwards (counting-allocator test) |
| `push(symbols, out)` | Takes any number of symbols; `out` receives `SyncOutput::Frame(&FrameInfo, &[i8])` (the symbols as received) and `SyncOutput::Transition` in stream order. At most `max_frames(n)` frames per push |
| `write_frame(symbols, ambiguity, out)` | The frame with its ambiguity applied (negated when inverted; −128 saturates to 127), as bytes holding `i8` |
| `discontinuity(out)` | The next input does not follow: a lock becomes `Lost` (event), frames not complete are dropped, the search restarts |
| `state()`, `counters()`, `last_distance()`, `reset()` | `SyncState` (`Searching`, `Locked`, `Lost`); `SyncCounters` (symbols, frames, markers accepted, with errors, missed, slips, acquisitions, losses, candidates refused); distance of the last marker examined; back to a new synchronizer (no event) |
| `FrameInfo` | `start` (stream position), `distance` (marker distance of the frame as delivered), `ambiguity` (`AsReceived` = 0, `Inverted` = 1), `marker_accepted` (false on a tolerated miss), `slip` (offset from the expected position) |

**Detection.** The domain is the soft-symbol stream before any decoding: the plugin passes the marker as it
appears on the channel (for a convolutionally coded link, the coded marker; GOES-R HRIT:
[goes-hrit.md](../protocols/goes-hrit.md#channel-coding), row HRIT-SYNC-04). Hard decisions are packed in a
64-bit word that rolls one symbol per position, so a candidate costs one XOR and one population count per
polarity. The inverted case is measured on the negated decisions (`s > 0`), so the distance reported is the
distance of the delivered frame; a zero soft symbol counts as positive either way. No error correction is
needed before the search: the stage boundary of the protocol document holds (soft symbols in, frames out).

**State machine.**

| From | Condition | To | Event |
|---|---|---|---|
| `Searching` or `Lost` | a candidate within `search_threshold`, then `confirm − 1` markers exactly one frame apart, each within `search_threshold` | `Locked`; every frame of the run is delivered, the confirming ones included | yes |
| `Searching` or `Lost` | a confirming marker missing | same state; the search resumes one symbol after the candidate | no (counted: candidates refused) |
| `Locked` | the next marker within `track_threshold` within `±slip_window` of where it is expected (smallest distance, then smallest offset; either polarity) | `Locked`; an offset other than 0 is a slip and re-aligns the frames | no (counted: slips) |
| `Locked` | no marker within `track_threshold`, at most `tolerate` times in a row | `Locked`; the frame is delivered where expected, `marker_accepted = false` | no (counted: missed) |
| `Locked` | the `tolerate + 1`-th miss in a row, or a discontinuity | `Lost`; the search restarts at the expected position minus the window | yes (counted: losses) |

The polarity is decided per frame, not held by the lock: a link may change it between frames (GOES-R HRIT
does, through its NRZ-M state), so a change of polarity is not a slip.

**Untrusted input.** Any length and value; every index is checked against the buffer, nothing panics
(deterministic fuzzing in the test suite and the libFuzzer target `frame_sync`).

**Benchmark** (`cargo bench -p swr-decoder --bench sync`, release, Windows `x86_64`, Intel Core i7-7700,
Rust 1.99.1, 2026-11-13, 52-symbol pattern, 16 384-symbol frames): searching through noise 3.5 ns per
symbol (0.33 % of one core at 927 000 symbols/s); locked, well under 0.1 ns per symbol (one marker check
per frame plus the buffer copy). Not measured on ARM64 (Phase 13).

## Errors

`ERROR_CODES`: `decoder.invalid_parameter` (`invalid_input`): a parameter of a block outside its range;
carries the block (`frame_sync`, `convolutional_code`) and parameter names.

## Tests

`cargo test -p swr-decoder` (synthetic streams generated in the test, fixed seeds): `src/code.rs` (NRZ-M,
impulse response equal to the polynomials, register state across calls, refusals); `tests/sync.rs` (30 frames
in random polarities delivered aligned and corrected with one transition; marker errors up to the search and
track thresholds and one beyond; loss after the tolerated misses and recovery, with one event per change; one
and two inserted and one removed symbol as slips, three beyond the window as a loss and re-acquisition; 20 M
random symbols: no lock and candidates within three times the binomial rate; a discontinuity; confirmation
counts 1–4 and a refused candidate; reset; refusals; deterministic fuzzing of 300 random configurations with
hostile values, gaps and resets; property test: frames and transitions independent of the split, 48 cases);
`tests/allocation.rs` (searching, confirming, tracking, slipping, losing and regaining without allocation).
The GOES-R HRIT vectors are in [swr-plugin-goes-hrit](swr-plugin-goes-hrit.md#frame-synchronization).

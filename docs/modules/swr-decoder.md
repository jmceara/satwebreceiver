# swr-decoder

Decoder Engine (`crates/swr-decoder`), layer 3 ([modules.md](../architecture/modules.md)). Requirements:
Frame Synchronization and Error Correction in [signal-processing.md](../requirements/signal-processing.md);
component decisions: [goestools-analysis.md](../protocols/goestools-analysis.md#component-decisions).

## Purpose and state

The channel layers shared by the protocol plugins, generic over their parameters: nothing here names a
protocol or holds a protocol value (the plugins pass them, each citing its source row). Delivered: frame
synchronization (task 079), the encoders that tell what a marker looks like on the channel, and error
correction (task 080). Frame headers and packets follow (tasks 081–083). Module state `Not Implemented`
(`descriptor()`): no decoder runs in the application until task 168 registers the GOES HRIT plugin.

## Layer and allowed dependencies

Layer 3. `swr-core` and the workspace `thiserror` (`swr-dsp` is allowed and not used yet); `proptest` in
tests only. Enforced by `crates/app/tests/dependency_direction.rs`.

## Encoders

`src/code.rs`, public module `swr_decoder::code`.

| Item | Meaning |
|---|---|
| `nrzm_encode(bits, initial)` | NRZ-M (differential) encoding `e[i] = e[i−1] ⊕ b[i]` from the state before the first bit |
| `nrzm_decode_packed(octets, previous)` | NRZ-M decoding in place of a packed bit string (most significant bit first), `previous` the encoded bit before the first; returns the last encoded bit |
| `ConvolutionalCode::new(K, polynomials, invert)` | Rate `1/n` (1 to 4 polynomials), constraint length 2–16. Polynomial bit `K−1` taps the newest input bit; outputs in polynomial order, each optionally inverted. `encode(bits, state)` from a register state (newest bit in bit 0); `outputs_of(register)`, `state_after(bits, state)`, `constraint()`, `rate_inverse()` |

Used to compute markers (task 079) and as the reference encoders of the decoders' tests (task 080).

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

## Error correction

Task 080. Every code and sequence is a parameter; the GOES-R HRIT values and their validation are in
[swr-plugin-goes-hrit](swr-plugin-goes-hrit.md#error-correction). Decision of task 075 applied: Rust
reimplementation from the published algorithms, no third-party code and no new dependency
([goestools-analysis.md](../protocols/goestools-analysis.md#component-decisions)).

| Item | Meaning |
|---|---|
| `viterbi::ViterbiDecoder::new(&code, max_bits)` | Soft-decision Viterbi decoder of a rate-`1/n` code, constraint length 2–10 (`MAX_CONSTRAINT`), blocks up to `max_bits` (≤ 2²⁰) input bits; all memory allocated here (one decision bit per state and bit) |
| `decode(symbols, start, end, out)` | Soft symbols (`i8`, a coded 1 is negative, 0 is an erasure) to packed bits, most significant first. `Boundary::Known(state)` or `Unknown` at each end; maximum likelihood over the whole block (one traceback from the end, no truncation depth). `ViterbiResult`: `bits`, `corrected_symbols` (hard decisions that differ from the re-encoded path: an **estimate** of the channel errors), `end_state` |
| `randomizer::PnSequence::new(polynomial, initial, len)` | Pseudo-random sequence of `h(x)` (bit `e` = coefficient of `x^e`, degree 2–32, constant term required) from a non-zero register, `len` octets, most significant bit first; `apply(data)` XORs it from the first octet |
| `reed_solomon::GaloisField::new(polynomial)` | GF(2^m), `m` 2–8, from a primitive polynomial (refused otherwise): `power`, `mul`, `div`, `trace` |
| `reed_solomon::DualBasis::new(&field, basis)` | Symbols as coordinates in the dual basis of `basis`: `z_i = Tr(x·b_i)`, `z_0` in the most significant bit; `to_conventional`, `to_dual` (tables computed from the definition) |
| `reed_solomon::ReedSolomon::new(&RsParameters)` | `field_polynomial`, `n` (≤ 2^m − 1, shorter = shortened), `k` (`n − k` even, ≤ 64), `first_root` `f`, `root_spacing` `s` (coprime with 2^m − 1), `dual_basis` (`Option` of the basis). `g(x) = ∏ (x − α^(s(f+j)))`; the first symbol is the highest degree, parity last. `encode(data, parity)`; `decode(codeword) -> Result<corrected, Uncorrectable>` |
| `reed_solomon::InterleavedRs::new(code, depth)` | Depth 1–16, symbol `j` of a block in codeword `j mod depth`; `decode(block) -> BlockResult { corrected, failed }` (`valid()` when none failed), `encode(block)`, `block_len()`, `data_len()` (the first `k × depth` symbols) |
| `correction::ConcatenatedDecoder::new(&CorrectionConfig)` | The chain of a synchronized frame: `code`, `marker` (bits before encoding), `differential`, `block_octets`, `randomizer`, `reed_solomon` (both optional) |
| `decode(frame) -> CorrectionResult` | `valid`, `viterbi_corrected`, `channel_symbols`, `rs_corrected`, `rs_failed`, `error_rate_estimate()`; `data()` is the corrected data (parity removed), `block()` the whole block; `counters()` (`CorrectionCounters`: frames, valid, corrected, uncorrectable, Viterbi corrections, channel symbols, RS corrections, refused), `reset()` |

**Order of the operations** (the protocol document's): Viterbi over the block after the marker → NRZ-M
decoding → de-randomization → Reed-Solomon; the marker is not decoded. The frame comes from
[frame synchronization](#frame-synchronization) in the pattern's polarity, so the encoder register after the
marker is known (the marker, NRZ-M encoded from state 0 for a differential link) and the decoder starts in that
state; the end of the block is decoded with an unknown end state (no look-ahead into the next frame).

**Reed-Solomon decoding**: syndromes, Berlekamp-Massey, Chien search, Forney (with the first root `f`). A
codeword is **uncorrectable** when the locator degree exceeds `(n − k)/2`, the roots are not that many distinct
positions inside the codeword, an error value or the locator derivative is 0, or the corrected word does not have
zero syndromes; it is then left exactly as received. A block with one uncorrectable codeword is invalid; the
data is never repaired by guessing.

**Untrusted input.** Any frame length (refused and counted unless exact), any symbol value; every index is
bounded by construction; nothing panics (deterministic fuzzing in the tests and the libFuzzer target
`error_correction`).

**Benchmark** (`cargo bench -p swr-decoder --bench correction`, release, Windows `x86_64`, Intel Core i7-7700,
Rust 1.99.1, 2026-11-13; rate 1/2 K = 7, RS(255,223)×4 dual basis, 16 384-symbol frames at 2.8 % channel
symbol errors): Viterbi 964 µs per frame (58.8 ns per symbol, 18.3× real time at 927 000 symbols/s, 5.5 % of
one core); the whole chain 1 045 µs per frame (16.9× real time, 5.9 % of one core). The butterfly form of the
add-compare-select loop halved the first version's 1 841 µs. Not measured on ARM64: Raspberry Pi real time is
verified in Phase 13 (tasks 127–129) and optimized in task 132, where the fallback of the component decision
(libcorrect through a native library) is weighed if the Raspberry Pi 3 misses its budget.

## Errors

`ERROR_CODES`: `decoder.invalid_parameter` (`invalid_input`): a parameter of a block outside its range, or an
input whose length the block refuses; carries the block (`frame_sync`, `convolutional_code`, `viterbi`,
`pn_sequence`, `reed_solomon`, `correction`) and parameter names. An uncorrectable codeword is not an error but
a result (`Uncorrectable`, `valid = false`).

## Tests

`cargo test -p swr-decoder` (synthetic streams generated in the test, fixed seeds): `src/code.rs` (NRZ-M,
impulse response equal to the polynomials, register state across calls, refusals); `tests/sync.rs` (30 frames
in random polarities delivered aligned and corrected with one transition; marker errors up to the search and
track thresholds and one beyond; loss after the tolerated misses and recovery, with one event per change; one
and two inserted and one removed symbol as slips, three beyond the window as a loss and re-acquisition; 20 M
random symbols: no lock and candidates within three times the binomial rate; a discontinuity; confirmation
counts 1–4 and a refused candidate; reset; refusals; deterministic fuzzing of 300 random configurations with
hostile values, gaps and resets; property test: frames and transitions independent of the split, 48 cases);
`tests/allocation.rs` (searching, confirming, tracking, slipping, losing and regaining without allocation; the
concatenated decoder on clean, corrected, uncorrectable and refused frames without allocation).
Error correction (task 080): `src/code.rs` (NRZ-M decoding across octets, register state), `src/viterbi.rs`
and `src/randomizer.rs` (clean block, maximal sequence period 255, refusals); `tests/correction.rs` (Viterbi:
0–120 sparse symbol errors → exact data and the injected count, unknown and known boundaries, Gaussian noise at
2.3 % hard errors → over 20 times fewer bit errors and a count within 10 % of the channel errors;
Reed-Solomon, conventional and dual basis: 0–16 errors → exact and counted, 17–40 → uncorrectable and left as
received, 300 trials each; a shortened code; interleaving with 16, 5, 0 and 17 errors per codeword; the CCSDS
sequence `FF 48 0E C0 9A`; the concatenated decoder through a test-only encoder of the whole chain with each
layer's counts; noise never valid, hostile lengths refused; 2 000 hostile codewords over random codes; property
test: encode–corrupt–decode recovers the data and the statistics equal the injected counts, 24 cases).
The GOES-R HRIT vectors are in [swr-plugin-goes-hrit](swr-plugin-goes-hrit.md#frame-synchronization).

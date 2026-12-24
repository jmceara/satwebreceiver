# swr-decoder

Decoder Engine (`crates/swr-decoder`), layer 3 ([modules.md](../architecture/modules.md)). Requirements:
Frame Synchronization and Error Correction in [signal-processing.md](../requirements/signal-processing.md);
component decisions: [goestools-analysis.md](../protocols/goestools-analysis.md#component-decisions).

## Purpose and state

The channel layers shared by the protocol plugins, generic over their parameters: nothing here names a
protocol or holds a protocol value (the plugins pass them, each citing its source row). Delivered: frame
synchronization (task 079), the encoders that tell what a marker looks like on the channel, error correction
(task 080), transfer frames and virtual channels (task 081), packets (task 082), file assembly and LRIT
headers (task 083), Rice decoding of CCSDS 121.0 (task 202, [Rice decoding](#rice-decoding)), MPEG transport stream to
datagrams (task 370, [Transport stream and datagrams](#transport-stream-and-datagrams)), and the channel layers of DVB-S2 (task 371, [DVB-S2](#dvb-s2)). Module state `Not Implemented`
(`descriptor()`); its blocks run in the application inside the stages of the GOES HRIT plugin, registered by
task 168 ([swr-plugin-goes-hrit.md](swr-plugin-goes-hrit.md#plugin-and-pipeline)). The Meteor LRPT link
decoder (task 289, [swr-plugin-meteor-lrpt.md](swr-plugin-meteor-lrpt.md#link-decoder)) uses frame
synchronization and the concatenated decoder with its own parameters (second coded output inverted,
conventional Reed-Solomon basis) without any change here: the existing parameters were sufficient.

## Layer and allowed dependencies

Layer 3. `swr-core` and the workspace `thiserror`; `swr-dsp` (its DVB-S2 receiver and test modulator) and `proptest` in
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
| `push(symbols, out)` | Takes any number of symbols; `out` receives `SyncOutput::Frame(&FrameInfo, &[i8])` (the symbols as received) and `SyncOutput::Transition` in stream order. At most `max_frames(n)` frames per push: `n / (frame_symbols - slip_window)` plus the confirmed run and the frame in progress (slips can bring frames closer than `frame_symbols`; the bound counted `n / frame_symbols` until task 086's fuzzing found it exceeded) |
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
| `viterbi::ViterbiDecoder::new(&code, max_bits)` | Soft-decision Viterbi decoder of a rate-`1/n` code, constraint length 2–10 (`MAX_CONSTRAINT`), blocks up to `max_bits` (≤ 2²⁰) input bits; all memory allocated here (one decision bit per state and bit). `ViterbiDecoder::reference` gives the plain `i32` form (the reference of the tests) |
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

**Vector form of the Viterbi decoder (task 239).** `src/acs.rs`. A rate-1/2 code whose two polynomials
tap the newest and the oldest bit of the register (the CCSDS K = 7 code among them) has branch metrics
`+m, −m, −m, +m` in every butterfly: the add-compare-select step is then the same operation on every
state, on `i16` metrics, eight or sixteen states per vector. For 64 states one kernel runs the whole block
with the metrics in registers (NEON on ARM64, SSE2 on `x86_64`, a portable version on other targets and as
the reference of the tests); the metrics are renormalized every 16 steps, the decisions are packed one bit
per state (one `u64` per step), the traceback has no branch and the correction count re-encodes the path
64 bits at a time. Other codes use the `i32` form. The decisions are bit-identical to the `i32` form (tests
on six codes, every boundary combination, worst-case metrics). `unsafe` only in the NEON and SSE2 kernels,
each with its `SAFETY` comment. The SSE2 kernel ran on `x86_64` (Windows, Intel Core i7-7700K, 2026-11-15, task 239 session 5): `the_vector_block_equals_the_portable_steps` and the whole suite of the crate pass in debug and in release (87 tests).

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
add-compare-select loop halved the first version's 1 841 µs. Raspberry Pi 4 (Cortex-A72 at 1.8 GHz,
Rust 1.100.0, 2026-11-15, the same benchmark): Viterbi 2 879 µs per frame with the `i32` form (16.3 % of one
core), **431 µs with the vector form (2.4 %)**; the whole chain 3 082 → 630 µs per frame. The Raspberry Pi 3
is measured in Phase 13 (tasks 127 and 128; Raspberry Pi 5: not tested).

## Transfer frames and virtual channels

Task 081. `src/frame.rs`, public module `swr_decoder::frame`: the transfer-frame primary header of the CCSDS
AOS (version-2) structure — version 2 bits, spacecraft identifier 8, virtual channel 6, frame counter 24, replay
flag 1, signalling 7 (the layout is the structure's; every value a protocol chooses is a parameter, GOES-R HRIT:
[swr-plugin-goes-hrit](swr-plugin-goes-hrit.md#frame-decoding)).

| Item | Meaning |
|---|---|
| `FrameHeader::parse(frame)`, `to_bytes()` | The six fields (`version`, `spacecraft_id`, `virtual_channel`, `counter`, `replay`, `spare`); `None` below 6 octets. `data_zone(frame)`: the octets after the header (no copy) |
| `DemuxConfig` | `frame_octets` (7–65 536), `version` (0–3), `fill_channel` (optional), `max_channels` (1–64), `max_frame_rate` (frames per second of the whole link, 0 disables the time rule), `reset_threshold` (1–2²⁴), `accept_nonzero_spare` |
| `Demultiplexer::new(&config)` | The channel table is reserved here at its maximum; nothing allocates afterwards (counting-allocator test) |
| `push(frame, time) -> FrameEvent` | `Frame(ChannelFrame { header, slot, first, gap })` in order on its channel; `Fill`, `Duplicate` (same counter as the channel's previous frame), `Overflow` (a channel beyond the maximum) and `Rejected(Length / Version / Reserved)` are discarded. `time`: stream time of the frame, when known |
| `uncorrectable()`, `link_discontinuity()` | Count a frame the upstream decoder could not correct (not parsed: its channel is unknown) and a link discontinuity |
| `channels()`, `channel(id)`, `counters()`, `reset()` | Per-channel and link counters; back to a new demultiplexer |

**Gap rule.** `d = (counter − last − 1) mod 2²⁴` frames are missing on the channel. When both frames carry a time
and the link rate is known, a `d` larger than the frames the link can carry in the elapsed time (rate × elapsed
× 1.01 + 2) is a **counter reset** (`GapKind::Reset`, `missing: None`, counted in `resets`, not as lost), and the
count is labeled an **estimate** when the elapsed time allows a full counter cycle; without time, `d` at or above
`reset_threshold` is a reset and the count assumes less than one cycle went by.

**Counters.** `ChannelCounters` (per channel): `virtual_channel`, `spacecraft_id` of its last frame, `frames`
delivered, `frames_lost` (sum of the gaps, resets excluded), `gaps`, `resets`, `duplicates`, `lost_estimate`,
`last_time`. `DemuxCounters` (link): `frames` presented (= data + fill + rejected + duplicates + overflow; an
uncorrectable frame counts in `frames` and `uncorrectable`), `data_frames`, `fill_frames`, `rejected` and its three
reasons, `frames_lost`, `lost_estimate`, `gaps`, `resets`, `duplicates`, `overflow`, `uncorrectable`,
`link_discontinuities`, `spacecraft_id` and `last_time` of the last valid frame. A frame lost after the last frame
of its channel is not visible until the channel's next frame.

## Packets

Task 082. `src/packet.rs`, public module `swr_decoder::packet`: source packets (CCSDS space packets) rebuilt from
the M_PDU of each virtual channel. Layouts are the structures' (M_PDU header: 5 spare bits and an 11-bit
first-header pointer; packet primary header: version 3 bits, type 1, secondary header flag 1, APID 11, sequence
flags 2, sequence count 14, data length 16).

| Item | Meaning |
|---|---|
| `PacketHeader::parse`, `to_bytes`, `total_octets` | The header fields; `total_octets` = 6 + data length + 1 |
| `Crc16::new(polynomial, initial)`, `compute` | CRC-16 most significant bit first, no reflection, no final XOR (table built once) |
| `ExtractorConfig` | `mpdu_octets` (3–65 536), `no_header_pointer`, `packet_version`, `packet_type`, `idle_apid` (optional), `max_packet_octets` (7–65 542), `crc` (optional: over the user data but its last 2 octets, which carry it), `max_channels` (1–64), `max_streams` (1–4 096) |
| `PacketExtractor::new(&config)` | Channel and stream tables reserved at their maximum; one reassembly buffer of `max_packet_octets` per channel at first sight; nothing allocates afterwards |
| `push(channel, mpdu, gap, out)` | One M_PDU of a channel; `gap` (`ZoneGap { missing }`) is the frame layer's marker before it. `out` receives `PacketEvent::Packet(Packet { channel, header, bytes, first, gap, tracked })` (the whole packet, borrowed: a packet inside one zone is never copied) and `PacketEvent::Lost { channel, apid, gap }`, at most `max_events()` per zone |
| `counters()`, `streams()`, `reset()` | `PacketCounters`, `StreamCounters` per (channel, APID) in order of first sight |

**Extraction.** A zone gap drops the channel's partial packet (counted `partial_discarded`, or `idle` when its
header says idle). With a packet in progress, the start of the zone completes it (its header first when it was
split); the first-header pointer must point exactly where it ends: a pointer inside it drops it, a pointer after
it or "no header" where one should start is a **boundary error** (counted) and the pointer wins. Without a packet
in progress, extraction starts at the pointer ("no header": the zone is skipped). Headers are validated (version,
type, `total_octets` ≤ maximum); an invalid header skips the rest of its zone (`invalid_headers`). A pointer
beyond the zone is a boundary error. Every length is checked against the zone and the maximum before use.

**Delivery.** Idle packets are counted and dropped. A packet failing the CRC is dropped (`crc_failed`); if its
stream is known and its count is the next one, the stream lost exactly it: the count advances, `packets_lost`
counts one and a `Lost` event is emitted. Otherwise the sequence check of its stream: the same count as the last
one is a duplicate (dropped); a jump `d = (count − last − 1) mod 2¹⁴ > 0` is a gap of `d` packets reported on the
packet, labeled an **estimate** when frames were lost on the channel since the stream's previous packet in a
number that can carry a full cycle of packets (lost frames × the most packets per zone ≥ 16 384), or in an unknown
number. A stream beyond `max_streams` is forwarded untracked (`stream_overflow`).

**Counters.** `PacketCounters`: `zones`, `zones_rejected` (wrong length), `packets` (valid, forwarded),
`packets_lost` (gaps plus CRC failures of known streams with the next count: each lost packet once),
`lost_estimate`, `gaps`, `partial_discarded`, `crc_failed`, `idle`, `invalid_headers`, `boundary_errors`,
`duplicates`, `channel_overflow`, `stream_overflow`. `StreamCounters`: `channel`, `apid`, `packets`,
`packets_lost`, `lost_estimate`, `gaps`, `crc_failed`, `duplicates`. A packet lost after the last packet of its
stream is not visible until the stream's next packet.

**Consumers.** GOES-R HRIT ([swr-plugin-goes-hrit](swr-plugin-goes-hrit.md)) and Meteor LRPT
([swr-plugin-meteor-lrpt](swr-plugin-meteor-lrpt.md#packets), task 290, no change here). LRPT has one sequence
counter shared by every APID: the per-stream gap and loss figures above assume a counter per stream and do not
apply there; that plugin counts losses on the shared counter itself.

## File assembly and LRIT headers

Task 083. `src/transport.rs` (`swr_decoder::transport`): the transport layer joins the packets of a stream into
a file under control of their sequence flags (1 first, 0 continuation, 2 last, 3 whole), removes the transport
header (10 octets: file counter 16 bits, file length in bits 64) and the trailer of every packet.

| Item | Meaning |
|---|---|
| `AssemblerConfig` | `packet_header_octets`, `trailer_octets`, `transport_header_octets` (10), `max_open` (1–256), `max_file_octets` (1–2³⁰), `max_segments` (1–2²⁰), `timeout` (optional, stream time) |
| `FileAssembler::new(&config)` | Table of open files reserved at `max_open`; each file's buffers grow with its data up to the maximum and are reused by later files |
| `push(channel, packet, missing, time, out)` | A verified packet; `missing`: packets of its stream lost just before it (`Some(None)` an unknown number). A first or whole packet closes the stream's open file (`Superseded`) and opens one; a continuation or last packet without an open file is an **orphan** (counted, dropped) |
| `lost(channel, apid, packets)`, `tick(now, out)`, `flush(out)` | A loss marker of the packet layer recorded in the stream's open file; files idle longer than the timeout closed (`Timeout`); every open file closed (`Flushed`) |
| `AssembledFile` | `channel`, `apid`, `file_counter`, `declared_bits`, `data` (borrowed), `segments` (offset, length and count of each packet's part), `missing` (`MissingPart { at, packets }`: offset in the received data, count when known; at most 64, further ones merged), `closure` (`Last`, `Superseded`, `Timeout`, `Evicted`, `Flushed`), times; `complete()` = closed by its last packet with nothing missing. A file closed otherwise gets a missing tail of unknown size |
| `counters()` | `AssemblerCounters`: `packets`, `files_complete`, `files_incomplete`, `orphan_packets`, `files_refused` (declared or grown beyond the maximum size or segments, first packet shorter than the transport header), `timeouts`, `evictions` (the least recently used file closed when the table is full) |

`src/lrit.rs` (`swr_decoder::lrit`): the header records of the CGMS LRIT/HRIT global specification
([lrit.md](../protocols/lrit.md#header-records)). `LritHeaders::parse(file)` checks the primary header (type 0,
length 16, first), the total header length (16 … file length) and that every record (type, length ≥ 3) lies
inside it, then gives `primary` (`file_type`, `total_header_length`, `data_field_bits`), `records()` (each
`HeaderRecord { header_type, offset, bytes }`, borrowed), `find(type)`, `len()`, and the global records
`image_structure()` (1), `image_navigation()` (2, the scaling fields signed, D6), `annotation()` (4),
`time_stamp()` (5: preamble octet, days, milliseconds, O9) and `ancillary_text()` (6). Unknown and
mission-specific types are kept as raw records; character fields are read as the ASCII prefix up to the first NUL
or non-ASCII octet (`text`). Errors: `LritError` (`TooShort`, `NoPrimaryHeader`, `HeaderLength`, `RecordLength`).

**Untrusted input** (frames, packets, files). Every length and identifier is range-checked before use, tables have
fixed maxima, nothing panics: deterministic fuzzing in `tests/frame.rs`, `tests/packet.rs`, `tests/transport.rs`
and the libFuzzer targets `frame_decoding`, `packet_extraction` and `lrit_file`.

## Rice decoding

Task 202. `src/rice.rs` (`swr_decoder::rice`): lossless Rice decoding of CCSDS 121.0, written from the standard
([ADR-020](../architecture/decisions/ADR-020-rice-decoder-reimplementation.md)); the protocol plugin passes the
parameters and applies its own conventions (GOES: [swr-plugin-goes-hrit.md](swr-plugin-goes-hrit.md#file-reconstruction)).

| Item | Meaning |
|---|---|
| `RiceParameters` | `bits_per_sample` (1–16), `block_size` (8, 16, 32, 64), `samples_per_line` (1–65 536), `preprocess` (unit-delay predictor and the mapping of its errors), `msb_first` (octet order of samples wider than 8 bits); `validate()`, `octets_per_sample()` (1 or 2), `octets_per_line()` |
| `RiceDecoder::new(parameters)` | Allocates one padded line; `DecoderError::InvalidParameter` (block `rice`) out of range |
| `decode(input, max_lines, out)` | Appends up to `max_lines` lines to `out`; stops at `max_lines`, at the end of the input, or when a line after the first starts in the last 7 bits and does not complete (the padding of the last octet); returns the lines appended. `RiceError::Truncated` (input ended inside a line) or `Invalid` (a fundamental sequence or a value beyond the sample range, a zero-block run past the end of the line); the complete lines before the error stay appended |
| `testing::encode(parameters, lines, choice)` | Feature `test-support` only: the inverse, choosing per block the shortest option or forcing split-sample with a given `k`, second extension or no compression |

Layout: a line is one reference sample interval, padded to whole blocks (padding samples decoded and dropped).
Option identifiers of 3 bits up to 8-bit samples and 4 bits up to 16: 0 then one bit (zero-block run, or second
extension), `k + 1` for split-sample (the fundamental sequences of the block, then the `k` low bits), all ones for
no compression. Zero-block runs: fundamental sequence `m` gives `m + 1` blocks up to 4, 4 means "remainder of
segment" (to the next multiple of 64 blocks or the end of the line), `m` blocks from 5. With preprocessing, the
reference sample (raw) follows the identifier (and the extension bit) in the first block of each line.

**Untrusted input.** The decoder never reads or writes outside its line, never appends more than `max_lines`
lines, and refuses any value outside the sample range: property tests in `tests/rice.rs` and the libFuzzer target
`rice` ([testing.md](../development/testing.md#rust-test-conventions)).

## DVB-S2

`dvbs2` (task 371; ETSI EN 302 307-1 V1.4.1) takes the soft bits of a frame to the packets of a transport stream. The
physical layer is in [swr-dsp](swr-dsp.md#dvb-s2-receiver). Implemented: rate 3/5 with frames of 64 800 bits (MODCOD 5) and one transport
stream of 188-octet packets; every other rate, short frames, generic or several streams and removed null packets are
refused by name.

| Item | Description |
|---|---|
| `FecDecoder::new(modcod, short, iterations)` | LDPC and BCH codes and the base-band descrambling. `decode(&soft)` gives a `FecOutcome`: `valid` (the BCH code accepted the frame), iterations, bits changed, bits corrected by the BCH code; `frame()` is the base-band frame |
| `BasebandHeader::parse` | The 10-octet header, or `Damaged` (CRC-8), `Unsupported`, `Malformed` |
| `PacketExtractor` | `push(frame, sink)` gives the packets that run over the frames, sync octet restored; `gap(sink)` where frames are missing. A packet is delivered when the next begins, because its CRC-8 travels there; the last before a gap is delivered without that check |
| `testing` (feature `test-support`) | The transmitter side, written from the equations of the standard and not from the decoder's arrangement of them |

- **LDPC.** Normalized min-sum (factor 3/4) by layers: the checks `j` with the same `j mod 72` form a layer, and each of
  its 11 bits per check is one rotation of a group of 360, so a layer is computed on arrays of 360 values that the
  compiler vectorizes. Some groups enter a layer more than once; the update adds differences, which stays exact. It stops
  at the first codeword.
- **BCH.** The remainder of the frame by the generator is zero for a clean frame, which ends the work. Up to 12 errors
  are corrected; a locator without all its roots in the frame is reported and the frame left as received.
- **Table.** The addresses are data of table B.5. The test checks what the standard implies (108 rows, nine information
  bits in each of the 25 920 checks, no bit twice in a check); a changed digit breaks it unless it is a multiple of 72.

Result (`cargo bench -p swr-decoder --bench dvbs2 -- 200`, release, Windows `x86_64`, Intel Core i7-7700K, Rust 1.100.0,
2026-12-23, synthetic, ideal receiver with Gaussian noise; the computer was in use by other programs, which
changed the times by up to two between runs):

| Es/N0 (dB) | Frames lost of 200 | Mean iterations | ms per frame | One core at 77.7 frames/s |
|---|---|---|---|---|
| 2.1 | 180 | 49.6 | 9.6 | 75 % |
| 2.2 | 49 | 42.0 | 13.4 | 104 % |
| 2.3 | 0 | 29.5 | 9.7 | 76 % |
| 2.5 | 0 | 19.7 | 6.7 | 52 % |
| 3.0 | 0 | 10.5 | 3.8 | 29 % |
| 6.0 | 0 | 3.4 | 1.1 | 8 % |

The standard gives 2.23 dB for quasi error free reception. No other platform was measured: a Raspberry Pi is not promised
to keep up near the threshold.

## Transport stream and datagrams

`mpegts` (task 370; ISO/IEC 13818-1 clause 2.4, ETSI EN 301 192 clause 7) turns packets of 188 octets into UDP
datagrams. `MpeExtractor::new(pid)` takes the packets one by one and gives the caller each datagram, borrowed.

- A section is used only when its CRC-32 matches. A lost, damaged or scrambled packet drops the open section; a
  section can only start where a packet has a pointer, so reception resumes there.
- A gap of the continuity counter is counted as the least number of packets that explains it (the counter has 16
  values). A repeated packet is ignored. An announced discontinuity is no loss.
- `udp_of_section` accepts one form: clear, without LLC/SNAP, one section per datagram, IPv4 with a correct header
  checksum, no fragment, UDP. Every other form is counted as unsupported, malformed or another table. The UDP checksum
  is not verified: the CRC-32 covers it.
- Memory: one buffer of 4 096 octets. `MpeCounters` has a counter for everything discarded.

`mpegts::testing` (feature `test-support`) is the multiplexer of the tests. No real transport stream was available: only
the datagrams inside are received data.

## Errors

`ERROR_CODES`: `decoder.invalid_parameter` (`invalid_input`): a parameter of a block outside its range, or an
input whose length the block refuses; carries the block (`frame_sync`, `convolutional_code`, `viterbi`,
`pn_sequence`, `reed_solomon`, `correction`, `frame_demux`, `packet_extractor`, `file_assembler`, `rice`) and
parameter names. Malformed frames, packets and files are not errors but counted results (rejections, `LritError`). An uncorrectable codeword is not an error but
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
Frames, packets and files (tasks 081–083): `tests/frame.rs` (header fields, demultiplexing and fill, gaps of one
and many frames and across the wrap-around, duplicates, resets by the time rule and by the threshold, a gap of more
than a cycle labeled an estimate, malformed frames, the channel maximum, refusals, deterministic fuzzing; property
tests: header round trip, removed frames counted exactly, 64 cases each); `tests/packet.rs` (a test-only packer:
packets ending at a zone end, headers split 1, 3 and 5 octets, many packets per zone, a packet of 8 192 octets
over ten zones, the smallest packets; a lost zone at each position of a spanning packet; sequence gaps,
duplicates and wrap-around; CRC failures of a known and an unknown stream; hostile pointers and lengths;
deterministic fuzzing; property test: packets split at random with zones dropped at random are recovered exactly
or reported lost, 48 cases); `tests/transport.rs` (whole and multi-packet files, missing parts at their offsets,
superseded files, orphans, timeout, eviction, flush, sizes refused; LRIT records, unknown types, malformed
lengths; deterministic fuzzing); `tests/allocation.rs` (demultiplexing and packet extraction allocate nothing
after the first frame of each channel, a lost frame included); `src/packet.rs` (CRC-16 of `123456789` is
`29B1`). The GOES-R HRIT vectors are in [swr-plugin-goes-hrit](swr-plugin-goes-hrit.md#frame-synchronization).
Rice decoding (task 202): `tests/rice.rs` (round trips through the test-only encoder for every option —
zero-block runs with and without "remainder of segment", second extension, split-sample with every `k`, no
compression — with and without preprocessing, block sizes 8–64, sample widths 1–16, lines padded or not, both
octet orders; the GOES image parameters, line by line as transmitted; stopping at `max_lines` and at the final
padding; a cut stream keeps its complete lines; invalid runs and sequences refused; parameters out of range;
property tests: random samples round-trip, hostile streams never panic or exceed `max_lines`); `src/rice.rs` (the
inverse mapping for every pair of 8-bit samples, the second-extension table). The bit-exact comparison with
Goestools is in `crates/app/tests/goes_hrit_transport.rs`
([swr-plugin-goes-hrit.md](swr-plugin-goes-hrit.md#file-reconstruction)).
Transport stream (task 370): `tests/mpegts.rs` (the CRC-32/MPEG-2 check value `0376E6E7`, every header field, refused
packets, sections packed one per packet and contiguous, section headers split between packets, every single lost packet
costs at most two datagrams, damaged, repeated, foreign, null and scrambled packets, impossible lengths and pointers, each
unsupported form; 650 received datagrams encapsulated and recovered with and without loss; property tests: noise and a
changed octet never give a wrong datagram).
DVB-S2 (task 371): `src/dvbs2/bch.rs` (roots of the twelve factors, 0 to 12 errors corrected anywhere, 13 to 5 000
reported and left as received); `tests/dvbs2.rs` (structure of the table, a coded frame satisfies the parity equations,
the first octets of the scrambling sequence `03 F6 08 34 30 B8`, 12 frames at 2.53 dB bit exact, frames at 0.8 dB and noise
never valid, no state between frames, refusals by name, packets over the frames, each lost frame costs only the packets it
touches, a damaged packet, headers; property tests: arbitrary frames, any division of the packets into frames).

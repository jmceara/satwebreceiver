#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Derivations of the GOES HRIT reference data sets (task 077). Standard library only.

Every derivation is deterministic: the same input and arguments give the same bytes; random
choices use random.Random(seed) and the seed is recorded in the manifest of the derived set.

  align <softbits.s8> <decoder-stats.jsonl> <frames.csv>
      Frame positions in the soft-bit stream of goesrecv. Its packetizer keeps a 64-symbol prelude
      before each 16 384-symbol coded frame and reports, per frame, the symbols it skipped while
      searching for the sync marker; so frame k starts at A_0 = 64 + skipped_0 and
      A_k = A_(k-1) + 16384 + skipped_k. The first 64 symbols of every frame are the encoded sync
      marker: the script prints, over the frames that passed Reed-Solomon, the largest Hamming
      distance between their hard decisions and the most common pattern (or its inverse) and the
      number of frames farther than 8 symbols. Only symbols 12-63 are compared: with K = 7 the
      first 6 coded pairs also depend on the last data bits of the previous frame.
  slice <softbits.s8> <frames.csv> <vcdu.raw> <first> <count> <out-softbits> <out-vcdu>
      Soft bits from 1 024 symbols before frame <first> to the end of frame <first+count-1> plus
      64 symbols, and the VCDUs that goesrecv produced from those frames.
  corrupt <vcdu.raw> <out> <seed> <frames> <bits>
      Flips <bits> random bits in each of <frames> random data VCDUs (not fill, virtual channel
      63), outside the 6-octet header, as a frame that passed Reed-Solomon wrongly would look.
  drop <vcdu.raw> <out> <seed> <count>
      Removes <count> random data VCDUs (not fill): lost frames, seen as counter gaps.
  truncate <vcdu.raw> <out> <keep>
      Keeps the first <keep> VCDUs.
  vcids <vcdu.raw>
      Per virtual channel: VCDU count, spacecraft id and counter gaps.
"""

import json
import random
import sys
from collections import Counter

VCDU = 892
FRAME = 16384
PRELUDE = 64
SYNC = 64
FILL_VCID = 63
MEMORY = 12  # coded symbols of the marker that still depend on the previous frame (K = 7)


def vcdus(path):
    data = open(path, "rb").read()
    if len(data) % VCDU:
        sys.exit(f"{path}: size {len(data)} is not a multiple of {VCDU}")
    return [data[i:i + VCDU] for i in range(0, len(data), VCDU)]


def align(soft_path, stats_path, out_path):
    rows = [json.loads(line) for line in open(stats_path) if line.strip()]
    soft = open(soft_path, "rb").read()
    offset, vcdu_index, out = PRELUDE, 0, []
    for k, row in enumerate(rows):
        offset += row["skipped_symbols"] + (FRAME if k else 0)
        ok = int(row["ok"])
        out.append((k, offset, row["skipped_symbols"], row["viterbi_errors"],
                    row["reed_solomon_errors"], ok, vcdu_index if ok else -1))
        vcdu_index += ok
    end = out[-1][1] + FRAME + SYNC
    if end > len(soft):
        sys.exit(f"last frame ends at {end}, past the {len(soft)} soft bits")

    def hard(off):
        return bytes(1 if b < 128 else 0 for b in soft[off:off + SYNC])  # int8 >= 0 is bit 1

    patterns = Counter(hard(r[1]) for r in out if r[5])
    marker, _ = patterns.most_common(1)[0]

    def distance(off):  # to the marker or to its inverse, on the symbols the marker alone fixes
        d = sum(a != b for a, b in zip(hard(off)[MEMORY:], marker[MEMORY:]))
        return min(d, SYNC - MEMORY - d)

    worst = max(distance(r[1]) for r in out if r[5])
    bad = sum(1 for r in out if r[5] and distance(r[1]) > 8)
    with open(out_path, "w", newline="\n") as f:
        f.write("frame,offset,skipped_symbols,viterbi_errors,reed_solomon_errors,ok,vcdu_index\n")
        for r in out:
            f.write(",".join(str(v) for v in r) + "\n")
    print(f"frames={len(out)} ok={vcdu_index} soft_bits={len(soft)} last_end={end} "
          f"sync_marker_worst_distance={worst} frames_beyond_8_symbols={bad} "
          f"marker_hard_bits={''.join(map(str, marker))}")


def slice_(soft_path, frames_path, vcdu_path, first, count, out_soft, out_vcdu):
    rows = [line.split(",") for line in open(frames_path).read().splitlines()[1:]]
    rows = [[int(v) for v in r] for r in rows]
    window = rows[first:first + count]
    start = window[0][1] - 1024
    end = window[-1][1] + FRAME + SYNC
    soft = open(soft_path, "rb").read()
    open(out_soft, "wb").write(soft[start:end])
    all_vcdus = vcdus(vcdu_path)
    picked = [all_vcdus[r[6]] for r in window if r[5]]
    open(out_vcdu, "wb").write(b"".join(picked))
    print(f"soft_bits_start={start} soft_bits={end - start} frames={len(window)} "
          f"ok={len(picked)} frame_offsets_in_slice={[r[1] - start for r in window[:3]]}...")


def data_indices(frames):
    return [i for i, v in enumerate(frames) if v[1] & 0x3F != FILL_VCID]


def corrupt(src, out, seed, frames, bits):
    rnd = random.Random(seed)
    data = [bytearray(v) for v in vcdus(src)]
    chosen = sorted(rnd.sample(data_indices(data), frames))
    for i in chosen:
        for bit in rnd.sample(range(6 * 8, VCDU * 8), bits):
            data[i][bit // 8] ^= 0x80 >> (bit % 8)
    open(out, "wb").write(b"".join(data))
    print(f"vcdus={len(data)} corrupted={chosen}")


def drop(src, out, seed, count):
    rnd = random.Random(seed)
    data = vcdus(src)
    removed = sorted(rnd.sample(data_indices(data), count))
    gone = set(removed)
    open(out, "wb").write(b"".join(v for i, v in enumerate(data) if i not in gone))
    print(f"vcdus={len(data)} removed={removed} kept={len(data) - len(removed)}")


def truncate(src, out, keep):
    data = vcdus(src)
    open(out, "wb").write(b"".join(data[:keep]))
    print(f"vcdus={len(data)} kept={min(keep, len(data))}")


def vcids(src):
    per, last, gaps, scid = Counter(), {}, Counter(), Counter()
    for v in vcdus(src):
        vcid = v[1] & 0x3F
        scid[((v[0] & 0x3F) << 2) | (v[1] >> 6)] += 1
        counter = (v[2] << 16) | (v[3] << 8) | v[4]
        if vcid in last and counter != (last[vcid] + 1) % (1 << 24):
            gaps[vcid] += 1
        last[vcid] = counter
        per[vcid] += 1
    print(f"spacecraft_id={dict(scid)}")
    for vcid in sorted(per):
        print(f"vcid={vcid} vcdus={per[vcid]} counter_gaps={gaps[vcid]}")


def main(argv):
    cmd, args = argv[1], argv[2:]
    if cmd == "align":
        align(*args)
    elif cmd == "slice":
        slice_(args[0], args[1], args[2], int(args[3]), int(args[4]), args[5], args[6])
    elif cmd == "corrupt":
        corrupt(args[0], args[1], int(args[2]), int(args[3]), int(args[4]))
    elif cmd == "drop":
        drop(args[0], args[1], int(args[2]), int(args[3]))
    elif cmd == "truncate":
        truncate(args[0], args[1], int(args[2]))
    elif cmd == "vcids":
        vcids(args[0])
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    main(sys.argv)

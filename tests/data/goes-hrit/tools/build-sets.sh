#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Regenerates every GOES HRIT reference result of task 077 from the three recordings, in order.
# Runs on Linux (WSL is fine) with a Goestools build. Outputs go to $OUT/<name>/; the catalogue
# (../README.md) says which of them are kept in the repository and which stay external.
#
# Usage:
#   GOESTOOLS=~/goestools-077 OUT=~/swr077/out bash build-sets.sh <recordings-dir>
#
# <recordings-dir> holds goes19-nominal.cs16, goes19-degraded.cs16 and goes19-noise.cs16
# (the .sigmf-data files of the IQ sets are the same bytes).

set -euo pipefail

REC="$1"
GOESTOOLS="${GOESTOOLS:-$HOME/goestools-077}"
OUT="${OUT:-$HOME/swr077/out}"
TOOLS="$(cd "$(dirname "$0")" && pwd)"
REF="$TOOLS/goestools-reference.sh"
DERIVE="python3 $TOOLS/derive.py"
export GOESTOOLS OUT

# 1. Recordings through goesrecv, goeslrit and goesproc. The scale brings the 8-bit RMS of the
#    nanomsg samples near 25 (recorded RMS 53.6, 16.0 and 25.4 in 12-bit units).
bash "$REF" "$REC/goes19-nominal.cs16"  goes19-nominal  0.5
bash "$REF" "$REC/goes19-degraded.cs16" goes19-degraded 1.5
bash "$REF" "$REC/goes19-noise.cs16"    goes19-noise    1.0

# 2. Marginal signal, derived: the first 20 s of the nominal recording plus Gaussian noise of
#    sigma 25 (12-bit units), seed 77.
mkdir -p "$OUT/.bin" "$OUT/derived"
gcc -O2 -Wall -Wextra -o "$OUT/.bin/swr-iqderive" "$TOOLS/swr-iqderive.c" -lm
"$OUT/.bin/swr-iqderive" awgn "$REC/goes19-nominal.cs16" "$OUT/derived/goes19-nominal-awgn25.cs16" \
  0 60000000 25 77
bash "$REF" "$OUT/derived/goes19-nominal-awgn25.cs16" goes19-nominal-awgn25 0.423

# 3. Frame positions in the soft bits and the committed slice (frames 1340-1379, two of which
#    fail Reed-Solomon).
N="$OUT/goes19-nominal"
$DERIVE align "$N/softbits.s8" "$N/decoder-stats.jsonl" "$N/frames.csv"
$DERIVE slice "$N/softbits.s8" "$N/frames.csv" "$N/vcdu.raw" 1340 40 \
  "$N/softbits-1340-40.s8" "$N/vcdu-1340-40.raw"
$DERIVE vcids "$N/vcdu.raw" | tee "$N/vcids.txt"

# 4. Per-virtual-channel streams, written by goespackets (Goestools) from the VCDU stream.
for vcid in 20 22 32 63; do
  ( cd "$N" && "$GOESTOOLS/build/src/goespackets/goespackets" --vcid "$vcid" --record \
      --filename "vcid-$vcid.raw" vcdu.raw ) > /dev/null
done

# 5. Error cases and an incomplete transmission derived from the nominal VCDU stream, each
#    assembled again by goeslrit and goesproc.
derive_vcdu() {
  local name="$1"; shift
  mkdir -p "$OUT/$name"
  $DERIVE "$@" | tee "$OUT/$name/derive.txt"
  bash "$REF" --post-only "$name" -
}
derive_vcdu goes19-vcdu-corrupted corrupt  "$N/vcdu.raw" "$OUT/goes19-vcdu-corrupted/vcdu.raw" 7 12 40
derive_vcdu goes19-vcdu-dropped   drop     "$N/vcdu.raw" "$OUT/goes19-vcdu-dropped/vcdu.raw" 11 12
derive_vcdu goes19-vcdu-truncated truncate "$N/vcdu.raw" "$OUT/goes19-vcdu-truncated/vcdu.raw" 1700

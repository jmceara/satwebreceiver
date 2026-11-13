#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Produces the independent reference results of a GOES HRIT IQ recording with Goestools
# (task 077). Runs on Linux (WSL is fine) next to a Goestools build; Goestools is never a
# dependency of SatWebReceiver and nothing it produces is built into the application.
#
# Usage:
#   GOESTOOLS=~/goestools-077 OUT=~/swr077/out \
#     bash goestools-reference.sh <recording.cs16> <name> <scale>
#
#   <recording.cs16>  ci16_le IQ at 3 000 000 samples/s, centered on the HRIT downlink
#   <name>            output folder name under $OUT
#   <scale>           int16 -> int8 factor for the nanomsg source of goesrecv (see swr-iqfeed.c)
#
# Steps: build swr-iqfeed and swr-nnsub; start goesrecv with a nanomsg sample source and its
# publishers on ipc sockets; record soft bits, VCDUs and the demodulator and decoder statistics;
# feed the recording in real time; stop; then assemble LRIT files with goeslrit and products with
# goesproc from the recorded VCDUs. Pacing is real time because the nanomsg SUB socket of goesrecv
# drops messages when the demodulator falls behind; the soft-bit count is checked afterwards.

set -euo pipefail

IQ="$1"; NAME="$2"; SCALE="$3"
GOESTOOLS="${GOESTOOLS:-$HOME/goestools-077}"
OUT="${OUT:-$HOME/swr077/out}"
RATE=3000000
TOOLS="$(cd "$(dirname "$0")" && pwd)"
BUILD="$GOESTOOLS/build"
BIN="$OUT/.bin"
DIR="$OUT/$NAME"
SOCK="/tmp/swr077-$$"

# goeslrit and goesproc on the recorded VCDUs. The stock goesproc configuration points at the
# install prefix for map overlays and color tables; it is rewritten to the source tree's share/.
post_process() {
  local d="$1"
  rm -rf "$d/lrit" "$d/products"
  mkdir -p "$d/lrit" "$d/products"
  sed "s#/usr/local/share/goestools#$GOESTOOLS/share#g" "$BUILD/share/goesproc-goesr.conf" \
    > "$d/goesproc.conf"
  # The stock file has no EMWIN handler (goesproc has no DCS handler at this commit).
  printf '\n[[handler]]\ntype = "emwin"\ndirectory = "./emwin"\n' >> "$d/goesproc.conf"
  ( cd "$d" && "$BUILD/src/goeslrit/goeslrit" --all --out lrit vcdu.raw ) > "$d/goeslrit.log" 2>&1 || true
  ( cd "$d" && "$BUILD/src/goesproc/goesproc" -c goesproc.conf -m packet --out products vcdu.raw ) \
    > "$d/goesproc.log" 2>&1 || true
}

if [ "$IQ" = "--post-only" ]; then   # re-run only goeslrit and goesproc on $OUT/<name>
  post_process "$DIR"
  exit 0
fi

mkdir -p "$BIN" "$DIR"
for p in swr-iqfeed swr-nnsub; do
  gcc -O2 -Wall -Wextra -I"$BUILD/include" -o "$BIN/$p" "$TOOLS/$p.c" \
    "$BUILD/vendor/nanomsg/libnanomsg.a" -lpthread -lanl -lm
done

cat > "$DIR/goesrecv.conf" <<EOF
[demodulator]
mode = "hrit"
source = "nanomsg"

[nanomsg]
sample_rate = $RATE
connect = "ipc://$SOCK-iq"

[costas]
max_deviation = 200e3

[quantization.soft_bit_publisher]
bind = "ipc://$SOCK-soft"
send_buffer = 16777216

[decoder.packet_publisher]
bind = "ipc://$SOCK-vcdu"
send_buffer = 16777216

[demodulator.stats_publisher]
bind = "ipc://$SOCK-dstats"

[decoder.stats_publisher]
bind = "ipc://$SOCK-xstats"

[monitor]
statsd_address = "udp4://localhost:18125"
EOF

"$BUILD/src/goesrecv/goesrecv" -c "$DIR/goesrecv.conf" > "$DIR/goesrecv.log" 2>&1 &
RECV=$!
sleep 1
"$BIN/swr-nnsub" "ipc://$SOCK-soft"   "$DIR/softbits.s8"         > "$DIR/sub-soft.log" &
S1=$!
"$BIN/swr-nnsub" "ipc://$SOCK-vcdu"   "$DIR/vcdu.raw"            > "$DIR/sub-vcdu.log" &
S2=$!
"$BIN/swr-nnsub" "ipc://$SOCK-dstats" "$DIR/demod-stats.jsonl"   > "$DIR/sub-dstats.log" &
S3=$!
"$BIN/swr-nnsub" "ipc://$SOCK-xstats" "$DIR/decoder-stats.jsonl" > "$DIR/sub-xstats.log" &
S4=$!
sleep 1

"$BIN/swr-iqfeed" send "$IQ" "ipc://$SOCK-iq" "$RATE" "$SCALE" 1.0 | tee "$DIR/feed.log"
sleep 5   # let the demodulator and decoder drain their queues

kill -INT "$S1" "$S2" "$S3" "$S4"
wait "$S1" "$S2" "$S3" "$S4" || true
kill -INT "$RECV" || true
sleep 1
kill -9 "$RECV" 2>/dev/null || true
wait "$RECV" 2>/dev/null || true
rm -f "$SOCK"-*

post_process "$DIR"

{
  echo "goestools_commit: $(git -C "$GOESTOOLS" rev-parse HEAD)"
  echo "platform: $(uname -srm)"
  echo "compiler: $(gcc --version | head -1)"
  echo "input: $IQ"
  echo "scale: $SCALE"
  echo "sample_rate: $RATE"
  cat "$DIR"/sub-*.log
} > "$DIR/run-info.txt"
cat "$DIR/run-info.txt"

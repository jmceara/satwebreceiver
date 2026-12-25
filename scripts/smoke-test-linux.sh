#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Smoke test of a Linux release artifact (docs/development/build.md#linux-release-artifacts).
#
#   scripts/smoke-test-linux.sh <artifact.tar.gz> [--image <container image>] [--platform <platform>]
#
# With --image it runs itself inside a new, unprivileged container of that image with nothing
# installed; without it, on this machine. It extracts the artifact into a temporary directory, starts
# it on port SWR_SMOKE_PORT (default 18790, loopback) with a temporary data directory, checks the
# interface, the version and the drivers, streams from the simulated receiver and removes everything.
set -euo pipefail

artifact=${1:?usage: smoke-test-linux.sh <artifact.tar.gz> [--image <image>] [--platform <platform>]}
shift
image=
platform=
while [ $# -gt 0 ]; do
    case $1 in
        --image) image=$2; shift 2 ;;
        --platform) platform=$2; shift 2 ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
done
port=${SWR_SMOKE_PORT:-18790}

if [ -n "$image" ]; then
    artifact=$(readlink -f "$artifact")
    self=$(readlink -f "${BASH_SOURCE[0]}")
    # The program refuses to run as root, the default user of a container.
    exec docker run --rm --user 1000:1000 ${platform:+--platform "$platform"} \
        -v "$artifact:/in/$(basename "$artifact"):ro" -v "$artifact.sha256:/in/$(basename "$artifact").sha256:ro" \
        -v "$self:/smoke.sh:ro" -e SWR_SMOKE_PORT="$port" "$image" bash /smoke.sh "/in/$(basename "$artifact")"
fi

fail() { echo "FAIL: $*" >&2; [ -f "$work/run.log" ] && tail -20 "$work/run.log" >&2; exit 1; }
work=$(mktemp -d)
pid=
cleanup() {
    [ -z "$pid" ] || { kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; }
    rm -rf "$work"
}
trap cleanup EXIT

[ -f "$artifact.sha256" ] && (cd "$(dirname "$artifact")" && sha256sum -c "$(basename "$artifact").sha256")
tar -xzf "$artifact" -C "$work"
dir=$(find "$work" -mindepth 1 -maxdepth 1 -type d -name 'satwebreceiver-*')
echo "system: $(. /etc/os-release && echo "$PRETTY_NAME"), $(uname -m), $(ldd --version | head -1)"

# No library of the system stands in for a bundled one, and none is missing.
resolved=$(ldd "$dir/satwebreceiver")
grep -q 'not found' <<< "$resolved" && fail "missing library: $(grep 'not found' <<< "$resolved")"
for soname in libairspy.so.0 librtlsdr.so.0 libusb-1.0.so.0; do
    path=$(sed -n "s/^[[:space:]]*$soname => \([^ ]*\) .*/\1/p" <<< "$resolved")
    # libusb is a dependency of the driver libraries, so ldd lists it once.
    [[ $path == "$dir/lib/"* ]] || fail "$soname is loaded from '${path:-nowhere}', not from the artifact"
done
echo "bundled libraries: resolved from lib/"

version=$("$dir/satwebreceiver" --version) || fail "--version"
echo "version: $version"
number=$(sed -n 's/^build_number=//p' "$dir/BUILD-INFO")
[[ $version == *".$number ("* ]] || fail "version does not show build number $number"

# Minimal HTTP client with what a bare system has.
http() { # <method> <path> [json body]
    local body=${3:-}
    exec 3<>"/dev/tcp/127.0.0.1/$port" || return 1
    printf '%s %s HTTP/1.1\r\nHost: 127.0.0.1:%s\r\nOrigin: http://127.0.0.1:%s\r\nContent-Type: application/json\r\nContent-Length: %s\r\nConnection: close\r\n\r\n%s' \
        "$1" "$2" "$port" "$port" "${#body}" "$body" >&3
    tr -d '\0' <&3
    exec 3<&-
}

# The simulated receiver is listed only when the configuration asks for it.
mkdir -p "$work/data"
printf '%s' '{"schemaVersion":1,"sdr":{"simulatedDevicesEnabled":true}}' > "$work/data/satwebreceiver.json"
SATWEBRECEIVER_NETWORK_PORT=$port "$dir/satwebreceiver" --data-dir "$work/data" > "$work/run.log" 2>&1 &
pid=$!
for _ in $(seq 1 120); do
    (exec 3<>"/dev/tcp/127.0.0.1/$port") 2>/dev/null && break
    kill -0 "$pid" 2>/dev/null || fail "the program stopped while starting"
    sleep 0.5
done

page=$(http GET /) || fail "no answer on port $port"
grep -q '^HTTP/1.1 200' <<< "$page" || fail "the interface is not served"
asset=$(grep -o '/assets/index-[A-Za-z0-9_-]*\.js' <<< "$page" | head -1)
[ -n "$asset" ] || fail "no script in the page"
http GET "$asset" | head -1 | grep -q ' 200' || fail "the script $asset is not served"
echo "interface: served ($asset)"

info=$(http GET /api/v1/system/info)
grep -q "\"number\":$number[,}]" <<< "$info" || fail "the API does not report build $number: $info"

# The first scan runs a moment after the start.
for _ in $(seq 1 30); do
    devices=$(http GET /api/v1/sdr/devices)
    grep -q '^HTTP/1.1 200' <<< "$devices" || fail "device list: $devices"
    json=${devices#*$'\r\n\r\n'}
    id=$(grep -o '"id":"simulated:[^"]*"' <<< "$json" | head -1 | cut -d'"' -f4)
    [ -z "$id" ] || break
    sleep 1
done
echo "devices: $json"
[ -n "$id" ] || fail "no simulated device"
encoded=${id//:/%3A}
http POST "/api/v1/sdr/devices/$encoded/connect" | head -1 | grep -q ' 200' || fail "connect $id"
# A device that was never configured needs its frequency, sample rate and gain.
settings='{"frequencyHz":137500000,"sampleRateSps":2400000,"gain":{"overallDb":10}}'
answer=$(http PUT "/api/v1/sdr/devices/$encoded/settings" "$settings")
head -1 <<< "$answer" | grep -q ' 200' || fail "settings: ${answer#*$'\r\n\r\n'}"
# Samples only flow while something reads them: a short recording does.
answer=$(http POST /api/v1/recordings "{\"device\":\"$id\",\"maxDurationSeconds\":5}")
head -1 <<< "$answer" | grep -q ' 201' || fail "recording: ${answer#*$'\r\n\r\n'}"
sleep 2
status=$(http GET "/api/v1/sdr/devices/$encoded/status")
grep -q '"lifecycle":"streaming"' <<< "$status" || fail "the simulated device is not streaming: ${status#*$'\r\n\r\n'}"
grep -q '"blocks":[1-9]' <<< "$status" || fail "no samples were read"
echo "stream: running, samples read"
sleep 5
http POST "/api/v1/sdr/devices/$encoded/disconnect" | head -1 | grep -q ' 200' || fail "disconnect $id"

kill -0 "$pid" 2>/dev/null || fail "the program stopped during the test"
kill -TERM "$pid"
wait "$pid" || fail "the program did not stop cleanly"
pid=
echo "PASS: $(basename "$artifact")"

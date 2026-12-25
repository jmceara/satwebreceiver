#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Installs one Debian package over an older one in a new container, with the data of a station whose
# database has an old schema (docs/operations/update.md):
#
#     scripts/test-deb-upgrade.sh <old.deb> <new.deb> --image <image>
#
# The settings, the accounts and the products must be the same after it, with a copy of the database from
# before the change; data of a newer version must be refused; the documented way back must work.
set -euo pipefail

if [ -z "${SWR_IN_CONTAINER+x}" ]; then
    old=$(readlink -f "${1:?usage: test-deb-upgrade.sh <old.deb> <new.deb> --image <image>}")
    new=$(readlink -f "${2:?the new package}")
    [ "${3:-}" = --image ] || { echo "give --image: this test installs packages" >&2; exit 2; }
    here=$(cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")/.." && pwd)
    exec docker run --rm -e SWR_IN_CONTAINER=1 -v "$old:/in/old.deb:ro" -v "$new:/in/new.deb:ro" \
        -v "$here/scripts/test-deb-upgrade.sh:/test.sh:ro" \
        -v "$here/crates/swr-storage/tests/data/db/sqlite/v0012.sqlite:/in/v0012.sqlite:ro" "${4:?image}" bash /test.sh
fi

export DEBIAN_FRONTEND=noninteractive
data=/var/lib/satwebreceiver
fail() { echo "FAIL: $*" >&2; [ -f /tmp/run.log ] && tail -20 /tmp/run.log >&2; exit 1; }
as_station() { su -s /bin/sh satwebreceiver -c "$1"; }
installed() { dpkg-query -W -f '${Version}' satwebreceiver; }
# Status of a request to the station.
status() {
    exec 3<>/dev/tcp/127.0.0.1/8791
    printf 'GET %s HTTP/1.1\r\nHost: 127.0.0.1:8791\r\nConnection: close\r\n\r\n' "$1" >&3
    head -1 <&3 | cut -d' ' -f2
    exec 3<&-
}
start() {
    as_station "exec satwebreceiver --data-dir $data" >/tmp/run.log 2>&1 &
    pid=$!
    for _ in $(seq 1 120); do
        (exec 3<>/dev/tcp/127.0.0.1/8791) 2>/dev/null && return
        kill -0 "$pid" 2>/dev/null || fail "the program stopped while starting"
        sleep 0.5
    done
    fail "no answer on the port of the settings"
}
stop() {
    for proc in /proc/[0-9]*; do
        [ "$(cat "$proc/comm" 2>/dev/null)" = satwebreceiver ] && kill -TERM "${proc#/proc/}"
    done
    timeout 60 tail --pid="$pid" -f /dev/null || fail "the program did not stop"
}

apt-get -qq -o Acquire::Retries=3 update
apt-get -qq install -y --no-install-recommends sqlite3 /in/old.deb >/tmp/apt.log 2>&1 || { tail /tmp/apt.log; fail "old package"; }
before=$(installed)
# The older package may be from before the data directory of the service.
install -d -o satwebreceiver -g satwebreceiver -m 750 "$data"

# The data of a station in use.
echo '{"schemaVersion": 2, "network": {"port": 8791}}' > "$data/satwebreceiver.json"
cp /in/v0012.sqlite "$data/metadata.sqlite"
mkdir -p "$data/products/goes"
head -c 100000 /dev/urandom > "$data/products/goes/image.bin"
chown -R satwebreceiver:satwebreceiver "$data"
product=$(sha256sum < "$data/products/goes/image.bin")
head -c 18 /dev/urandom | base64 > /tmp/password
as_station "satwebreceiver create-admin --user keeper --data-dir $data" < /tmp/password >/dev/null || fail "administrator"

apt-get -qq install -y --no-install-recommends /in/new.deb >/tmp/apt.log 2>&1 || { tail /tmp/apt.log; fail "upgrade"; }
[ "$(installed)" != "$before" ] || fail "the same version"
echo "upgraded: $before -> $(installed)"
grep -q 8791 "$data/satwebreceiver.json" || fail "the settings changed"

start
[ "$(status /api/v1/logs)" = 401 ] || fail "the accounts are not in force: $(status /api/v1/logs)"
stop
[ "$(sha256sum < "$data/products/goes/image.bin")" = "$product" ] || fail "a product changed"
copy=$(ls "$data"/backups/metadata.sqlite.before-v12-to-v*) || fail "no copy of the database"
[ "$(sqlite3 "$copy" 'SELECT max(version) FROM schema_migrations')" = 12 ] || fail "the copy is not of the old schema"
echo "kept: settings, accounts, products; copy: $(basename "$copy")"

# Data of a newer version.
sqlite3 "$data/metadata.sqlite" "INSERT INTO schema_migrations SELECT 9999, name, checksum, applied_at, app_version FROM schema_migrations LIMIT 1"
chown satwebreceiver:satwebreceiver "$data"/metadata.sqlite*
sum=$(sha256sum < "$data/metadata.sqlite")
code=0
as_station "satwebreceiver --data-dir $data" >/tmp/refused.log 2>&1 || code=$?
[ "$code" = 6 ] || fail "exit code $code with newer data: $(cat /tmp/refused.log)"
[ "$(sha256sum < "$data/metadata.sqlite")" = "$sum" ] || fail "the refusal changed the database"
echo "newer data: $(head -c 160 /tmp/refused.log)"

# The documented way back.
rm -f "$data/metadata.sqlite-wal" "$data/metadata.sqlite-shm"
cp "$copy" "$data/metadata.sqlite"
chown satwebreceiver:satwebreceiver "$data/metadata.sqlite"
start
stop
echo "PASS: $before -> $(installed)"

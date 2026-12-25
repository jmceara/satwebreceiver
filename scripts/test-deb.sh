#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Checks a Debian package in new containers (docs/operations/packaging.md#checks):
#
#     scripts/test-deb.sh <package.deb> --image <image> [--platform <platform>]   install, run, remove
#     scripts/test-deb.sh <package.deb> --lint                                    lintian (Debian 13)
#
# The containers use the Debian or Ubuntu mirrors; nothing is installed on this computer.
set -euo pipefail

deb=$(readlink -f "${1:?usage: test-deb.sh <package.deb> --image <image> | --lint}")
shift
image=
platform=
lint=
while [ $# -gt 0 ]; do
    case $1 in
        --image) image=$2; shift 2 ;;
        --platform) platform=$2; shift 2 ;;
        --lint) lint=1; image=debian:trixie-slim; shift ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
done

if [ -n "$image" ]; then
    self=$(readlink -f "${BASH_SOURCE[0]}")
    exec docker run --rm ${platform:+--platform "$platform"} -e SWR_IN_CONTAINER="${lint:+lint}" \
        -v "$deb:/in/$(basename "$deb"):ro" -v "$self:/test.sh:ro" "$image" bash /test.sh "/in/$(basename "$deb")"
fi
[ -n "${SWR_IN_CONTAINER+x}" ] || { echo "give --image or --lint: this test installs packages" >&2; exit 2; }

export DEBIAN_FRONTEND=noninteractive
fail() { echo "FAIL: $*" >&2; [ -f /tmp/run.log ] && tail -20 /tmp/run.log >&2; exit 1; }
apt-get -qq -o Acquire::Retries=3 update

if [ "$SWR_IN_CONTAINER" = lint ]; then
    apt-get -qq install -y --no-install-recommends lintian >/dev/null 2>&1
    lintian --version
    lintian --allow-root --no-cfg --tag-display-limit 0 --fail-on error,warning "$deb" || fail "lintian"
    echo "PASS: lint of $(basename "$deb")"
    exit
fi

echo "system: $(. /etc/os-release && echo "$PRETTY_NAME"), $(dpkg --print-architecture)"
before=$(find /usr /etc /var/lib -xdev -name '*satwebreceiver*' 2>/dev/null | wc -l)
[ "$before" = 0 ] || fail "the image already has the program"
apt-get -qq install -y --no-install-recommends "$deb" >/tmp/apt.log 2>&1 || { tail -20 /tmp/apt.log; fail "installation"; }
echo "installed: $(dpkg-query -W -f '${Package} ${Version} ${Architecture} ${Status}' satwebreceiver)"
# Container images leave out the documentation of every package; the licences must still be in this one.
! dpkg --verify satwebreceiver | grep -vE ' /usr/share/(doc|man|lintian)/' || fail "files differ from the package"
contents=$(dpkg-deb -c "$deb")
for path in licenses/THIRD-PARTY-NOTICES.md licenses/native/libusb-COPYING licenses/rust/INDEX.txt copyright BUILD-INFO; do
    grep -q " ./usr/share/doc/satwebreceiver/$path$" <<< "$contents" || fail "$path is not in the package"
done

[ "$(id -gn satwebreceiver)" = satwebreceiver ] || fail "account"
[ "$(id -u satwebreceiver)" -lt 1000 ] || fail "not a system account"
getent passwd satwebreceiver | grep -q nologin || fail "the account can sign in"
bash /var/lib/dpkg/info/satwebreceiver.postinst configure || fail "the installation script cannot run twice"
grep -q '60a1.*GROUP="plugdev"' /usr/lib/udev/rules.d/70-satwebreceiver.rules || fail "device rules"
id -nG satwebreceiver | grep -qw plugdev || fail "the account is not in the group of the device rules"

resolved=$(ldd /usr/lib/satwebreceiver/satwebreceiver)
! grep -q 'not found' <<< "$resolved" || fail "missing library: $resolved"
for soname in libairspy.so.0 librtlsdr.so.0 libusb-1.0.so.0; do
    grep -q "$soname => /usr/lib/satwebreceiver/lib/" <<< "$resolved" || fail "$soname is not the bundled one"
done
version=$(satwebreceiver --version)
echo "version: $version"
[[ $version == *" $(dpkg-query -W -f '${Version}' satwebreceiver) "* ]] || fail "the program and the package differ in version"

state=$(stat -c '%U:%G %a' /var/lib/satwebreceiver)
[ "$state" = "satwebreceiver:satwebreceiver 750" ] || fail "data directory: $state"
[ -L /etc/systemd/system/multi-user.target.wants/satwebreceiver.service ] || fail "the service does not start with the system"

# The program refuses root; it runs here as the account of the station, through /usr/bin. A container has
# no systemd: the service itself is verified on a machine.
! satwebreceiver --data-dir /tmp/root >/tmp/root.log 2>&1 || fail "it ran as root"
grep -q 'does not run as root' /tmp/root.log || fail "root: $(cat /tmp/root.log)"
[ ! -e /tmp/root ] || fail "root created files"
ln -s /var/lib/satwebreceiver /tmp/station
su -s /bin/sh satwebreceiver -c 'satwebreceiver --check --data-dir /tmp/station' || fail "--check"
# su, not runuser with a login: the account has no shell.
su -s /bin/sh satwebreceiver -c 'exec satwebreceiver --data-dir /tmp/station' >/tmp/run.log 2>&1 &
pid=$!
for _ in $(seq 1 120); do
    (exec 3<>/dev/tcp/127.0.0.1/8790) 2>/dev/null && break
    kill -0 "$pid" 2>/dev/null || fail "the program stopped while starting"
    sleep 0.5
done
exec 3<>/dev/tcp/127.0.0.1/8790 || fail "no answer"
printf 'GET / HTTP/1.1\r\nHost: 127.0.0.1:8790\r\nConnection: close\r\n\r\n' >&3
answer=$(tr -d '\0' <&3)
exec 3<&-
grep -q '^HTTP/1.1 200' <<< "$answer" || fail "the interface is not served"
[ -n "$(find /tmp/station/ -type f -user satwebreceiver -print -quit)" ] || fail "nothing written by the account"
echo "interface: served, data written by the account"
su -s /bin/sh satwebreceiver -c 'satwebreceiver --check --data-dir /tmp/station' | grep -q "the station is running" || fail "--check beside the station"
# The program itself, not the su that started it (which has another name).
for proc in /proc/[0-9]*; do
    [ "$(cat "$proc/comm" 2>/dev/null)" = satwebreceiver ] && kill -TERM "${proc#/proc/}"
done
timeout 60 tail --pid="$pid" -f /dev/null || fail "the program did not stop"

# Products on another disk, reached by a link in the data directory.
mkdir -p /srv/products && echo image > /srv/products/image && ln -s /srv/products /var/lib/satwebreceiver/other-disk

apt-get -qq remove -y satwebreceiver >/dev/null 2>&1 || fail "removal"
left=$(find /usr /lib -xdev -name '*satwebreceiver*' 2>/dev/null)
[ -z "$left" ] || fail "left after the removal: $left"
[ -f /var/lib/satwebreceiver/satwebreceiver.sqlite ] || [ -d /var/lib/satwebreceiver/logs ] || fail "the data were removed"
apt-get -qq purge -y satwebreceiver >/dev/null 2>&1 || fail "purge"
[ -z "$(find /etc -name 'satwebreceiver.service*' 2>/dev/null)" ] || fail "the service is still registered"
[ ! -e /var/lib/satwebreceiver ] || fail "the purge left the data"
[ -f /srv/products/image ] || fail "the purge deleted files outside the data directory"
echo "removed with the data kept; purged with the data, and nothing outside them"
echo "PASS: $(basename "$deb")"

#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Builds and installs the RTL-SDR Blog library (rtl-sdr.com, github.com/rtlsdrblog/rtl-sdr-blog),
# release V1.4.0, the library the driver-rtlsdr feature supports (docs/hardware/rtl-sdr.md#library).
# Linux only; called by run.sh after an explicit yes, or run by hand. Steps, from the library's
# README (V1.4.0): remove the distribution's librtlsdr packages, install the build dependencies,
# build the tag (its commit is checked) with the udev rules, install under /usr/local, run ldconfig,
# and blacklist the DVB-T kernel driver so it does not hold the unit. Needs administrator rights
# (sudo) for the package, install and system-configuration steps.
set -euo pipefail

TAG="V1.4.0"
COMMIT="aed0ea19f3a273370a13c9009b96313c75d54c7b"
REPO="https://github.com/rtlsdrblog/rtl-sdr-blog"
BLACKLIST="/etc/modprobe.d/blacklist-rtlsdr-dvb.conf"

[ "$(uname -s)" = "Linux" ] || { echo "install-rtlsdr-blog.sh: Linux only" >&2; exit 1; }
SUDO=""
[ "$(id -u)" -eq 0 ] || SUDO="sudo"

echo "Removing the distribution's librtlsdr packages, if any"
installed="$(dpkg-query -W -f='${Package} ${Status}\n' 'librtlsdr*' 'rtl-sdr' 2>/dev/null \
    | awk '$4 == "installed" {print $1}' || true)"
if [ -n "$installed" ]; then
    # shellcheck disable=SC2086
    $SUDO apt-get purge -y $installed
fi

echo "Installing the build dependencies"
$SUDO apt-get install -y build-essential cmake pkg-config git libusb-1.0-0-dev

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
git clone --quiet --depth 1 --branch "$TAG" "$REPO" "$work/rtl-sdr-blog"
actual="$(git -C "$work/rtl-sdr-blog" rev-parse HEAD)"
if [ "$actual" != "$COMMIT" ]; then
    echo "install-rtlsdr-blog.sh: tag $TAG is commit $actual, expected $COMMIT; nothing was installed" >&2
    exit 1
fi

cmake -S "$work/rtl-sdr-blog" -B "$work/build" -DINSTALL_UDEV_RULES=ON -DCMAKE_BUILD_TYPE=Release
cmake --build "$work/build" -j "$(nproc)"
$SUDO cmake --install "$work/build"
$SUDO ldconfig

if [ ! -f "$BLACKLIST" ]; then
    echo "blacklist dvb_usb_rtl28xxu" | $SUDO tee "$BLACKLIST" >/dev/null
    echo "Blacklisted the DVB-T driver in $BLACKLIST (takes effect after unplugging the unit or rebooting)"
fi
if command -v udevadm >/dev/null 2>&1; then
    $SUDO udevadm control --reload-rules || true
fi
echo "RTL-SDR Blog library $TAG installed under /usr/local"

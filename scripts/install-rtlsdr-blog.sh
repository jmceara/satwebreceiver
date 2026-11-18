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
RULES="/etc/udev/rules.d/rtl-sdr.rules"

# Device access: the udev rules (any local user may open the unit), the DVB-T driver blacklist, and
# the application of both to a unit that is already plugged in (unload the driver, reload, retrigger).
# Idempotent; also run by `--access-only` when the library was already installed.
setup_device_access() {
    $SUDO -v || { echo "install-rtlsdr-blog.sh: administrator rights are required to configure device access" >&2; exit 1; }
    if ! ls /etc/udev/rules.d/*rtl*sdr*.rules >/dev/null 2>&1; then
        printf '%s\n' \
            'SUBSYSTEMS=="usb", ATTRS{idVendor}=="0bda", ATTRS{idProduct}=="2832", ENV{ID_SOFTWARE_RADIO}="1", MODE="0660", GROUP="plugdev"' \
            'SUBSYSTEMS=="usb", ATTRS{idVendor}=="0bda", ATTRS{idProduct}=="2838", ENV{ID_SOFTWARE_RADIO}="1", MODE="0660", GROUP="plugdev"' \
            | $SUDO tee "$RULES" >/dev/null
        echo "Installed the udev rules in $RULES"
    fi
    # The rules grant access to the plugdev group: the user who runs the application must be in it.
    target_user="${SUDO_USER:-$(id -un)}"
    if getent group plugdev >/dev/null 2>&1 && ! id -nG "$target_user" | tr ' ' '\n' | grep -qx plugdev; then
        $SUDO usermod -aG plugdev "$target_user"
        echo "Added $target_user to the plugdev group (log out and in again for it to take effect)"
    fi
    if [ ! -f "$BLACKLIST" ]; then
        echo "blacklist dvb_usb_rtl28xxu" | $SUDO tee "$BLACKLIST" >/dev/null
        echo "Blacklisted the DVB-T driver in $BLACKLIST"
    fi
    # Release a unit the kernel DVB-T driver already holds, without needing a reboot.
    for module in dvb_usb_rtl28xxu rtl2832_sdr rtl2832 r820t; do
        if lsmod 2>/dev/null | awk '{print $1}' | grep -qx "$module"; then
            $SUDO rmmod "$module" 2>/dev/null || echo "Could not unload $module: unplug and replug the unit or reboot"
        fi
    done
    if command -v udevadm >/dev/null 2>&1; then
        $SUDO udevadm control --reload-rules || true
        $SUDO udevadm trigger --subsystem-match=usb --action=change || true
    fi
}

if [ "${1:-}" = "--access-only" ]; then
    setup_device_access
    echo "RTL-SDR device access configured; unplug and replug the unit if it is still reported as in use"
    exit 0
fi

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

setup_device_access
echo "RTL-SDR Blog library $TAG installed under /usr/local"

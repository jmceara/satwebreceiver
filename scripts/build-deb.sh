#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Debian package from a Linux release archive (docs/operations/packaging.md#debian-package):
#
#     scripts/build-deb.sh <satwebreceiver-…-linux-{x86_64,arm64}.tar.gz> [output directory]
#
# Repacks the files of the portable archive, so both hold the same program; nothing is compiled.
# Needs dpkg-deb, tar and gzip. scripts/build-linux.sh calls it after building the archive.
set -euo pipefail

archive=$(readlink -f "${1:?usage: build-deb.sh <archive.tar.gz> [output directory]}")
out=$(readlink -f "${2:-$(dirname "$archive")}")
packaging=$(cd "$(dirname "${BASH_SOURCE[0]}")/../packaging/debian" && pwd)
die() { echo "build-deb.sh: $*" >&2; exit 1; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
umask 022
tar -xzf "$archive" -C "$work"
from=$(find "$work" -mindepth 1 -maxdepth 1 -type d -name 'satwebreceiver-*')
info() { sed -n "s/^$1=//p" "$from/BUILD-INFO"; }
name=$(info name)
version=$(sed -n 's/^satwebreceiver-\([0-9.]*\)-linux-.*/\1/p' <<< "$name")
[ -n "$version" ] || die "no version in BUILD-INFO of $archive"
case $name in
    *-linux-x86_64) arch=amd64 ;;
    *-linux-arm64) arch=arm64 ;;
    *) die "unknown architecture: $name" ;;
esac
export SOURCE_DATE_EPOCH
SOURCE_DATE_EPOCH=$(date -d "$(info commit_date)" +%s)

root=$work/root
doc=$root/usr/share/doc/satwebreceiver
install -d "$root/DEBIAN" "$root/usr/bin" "$root/usr/lib/satwebreceiver/lib" \
    "$root/usr/lib/udev/rules.d" "$root/usr/lib/systemd/system" "$doc" "$root/usr/share/man/man1" "$root/usr/share/lintian/overrides"
install -m 755 "$from/satwebreceiver" "$root/usr/lib/satwebreceiver/satwebreceiver"
install -m 644 "$from"/lib/* "$root/usr/lib/satwebreceiver/lib/"
ln -s ../lib/satwebreceiver/satwebreceiver "$root/usr/bin/satwebreceiver"

# The rules of the driver projects keep their group, plugdev, which every Debian has and the other SDR
# programs use too: a group of the station would take the receivers away from them. uaccess gives the
# receiver to whoever sits at the computer; it only works in a file numbered below 73.
{
    echo "# Device access of the receivers for SatWebReceiver, from the rules of airspyone_host and rtl-sdr-blog."
    sed -e 's/GROUP="plugdev"/&, TAG+="uaccess"/' -e 's/^ATTR{idVendor}/SUBSYSTEM=="usb", &/' "$from"/udev/*.rules
} > "$root/usr/lib/udev/rules.d/70-satwebreceiver.rules"
grep -q 'GROUP="plugdev", TAG+="uaccess"' "$root/usr/lib/udev/rules.d/70-satwebreceiver.rules" || die "no device rule was made"

install -m 644 "$packaging/satwebreceiver.service" "$root/usr/lib/systemd/system/satwebreceiver.service"

cp -r "$from/licenses" "$doc/licenses"
rm "$doc/licenses/LICENSE" # the GPL-3 text is in /usr/share/common-licenses
install -m 644 "$from/BUILD-INFO" "$doc/BUILD-INFO"
install -m 644 "$packaging/copyright" "$doc/copyright"
install -m 644 "$packaging/lintian-overrides" "$root/usr/share/lintian/overrides/satwebreceiver"
gzip -9n < "$packaging/satwebreceiver.1" > "$root/usr/share/man/man1/satwebreceiver.1.gz"
maintainer=$(sed -n 's/^Maintainer: //p' "$packaging/control.in")
gzip -9n > "$doc/changelog.gz" <<EOL
satwebreceiver ($version) stable; urgency=medium

  * Build $(info build_number) of commit $(info commit).

 -- $maintainer  $(LC_ALL=C date -u -d "@$SOURCE_DATE_EPOCH" '+%a, %d %b %Y %H:%M:%S +0000')
EOL
find "$root" -type f ! -path '*/satwebreceiver/satwebreceiver' -exec chmod 644 {} +
find "$root" -type d -exec chmod 755 {} +

(cd "$root" && find usr -type f -printf '%P\0' | LC_ALL=C sort -z | sed -z 's|^|usr/|' | xargs -0 md5sum) > "$root/DEBIAN/md5sums"
size=$(du -sk --apparent-size --exclude=DEBIAN "$root" | cut -f1)
sed -e "s/@VERSION@/$version/" -e "s/@ARCH@/$arch/" -e "s/@SIZE@/$size/" "$packaging/control.in" > "$root/DEBIAN/control"
install -m 755 "$packaging/postinst" "$packaging/prerm" "$packaging/postrm" "$root/DEBIAN/"

deb=$out/satwebreceiver_${version}_$arch.deb
find "$root" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +
dpkg-deb --root-owner-group -Zxz --build "$root" "$deb" >/dev/null
(cd "$out" && sha256sum "$(basename "$deb")" > "$(basename "$deb").sha256")
echo "Debian package:  $deb"

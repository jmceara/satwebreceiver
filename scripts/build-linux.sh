#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# One command for the Linux release artifact (docs/development/build.md#linux-release-artifacts):
#
#     scripts/build-linux.sh [--arch x86_64|arm64]
#
# It writes the portable archive, the Debian package and the sources of the bundled libraries.
# arm64 is cross compiled on the same x86_64 host (Raspberry Pi 3 and 4, Cortex-A53 baseline).
# Needs git, curl, sha256sum, tar and Docker on a Linux x86_64 host; no Rust or Node on the host.
# It builds what is committed (git archive of SWR_BUILD_COMMIT, default HEAD), never the working
# tree. Environment:
#     SWR_BUILD_NUMBER  build number (ADR-012); default: scripts/next-build-number.py of this host.
#                       Under WSL pass the number allocated on the Windows side.
#     SWR_BUILD_COMMIT  commit to build; default HEAD.
#     SWR_BUILD_WORK    work directory (caches, temporary files); default ~/.cache/satwebreceiver-release
#     CARGO_BUILD_JOBS  parallel compile jobs; default: every core.
#     SWR_OUT_DIR       where the artifacts are written; default $SWR_BUILD_WORK/out
set -euo pipefail

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
arch=x86_64
while [ $# -gt 0 ]; do
    case $1 in
        --arch) arch=${2:?--arch needs x86_64 or arm64}; shift 2 ;;
        *) echo "build-linux.sh: unknown argument: $1" >&2; exit 2 ;;
    esac
done
case $arch in
    x86_64) target=x86_64-unknown-linux-gnu ;;
    arm64 | aarch64) arch=arm64; target=aarch64-unknown-linux-gnu ;;
    *) echo "build-linux.sh: unsupported architecture: $arch" >&2; exit 2 ;;
esac
glibc_max=2.31
node_image=node:24-bookworm-slim@sha256:57701ab7c5e907b8a28c043c4ae5dad66156fc2016bc05602f07d688cf2c0202

die() { echo "build-linux.sh: $*" >&2; exit 1; }
for tool in git curl sha256sum tar gzip docker; do
    command -v "$tool" >/dev/null || die "$tool is required"
done

git_repo() { git -c safe.directory="$repo" -C "$repo" "$@"; }
commit=$(git_repo rev-parse --verify "${SWR_BUILD_COMMIT:-HEAD}^{commit}")
commit_time=$(git_repo log -1 --format=%ct "$commit")
commit_date=$(git_repo log -1 --format=%cI "$commit")

if [ -z "${SWR_BUILD_NUMBER:-}" ]; then
    if grep -qi microsoft /proc/version 2>/dev/null; then
        die "under WSL set SWR_BUILD_NUMBER to the number of the Windows side (python scripts/next-build-number.py)"
    fi
    SWR_BUILD_NUMBER=$(python3 "$repo/scripts/next-build-number.py")
fi
[[ $SWR_BUILD_NUMBER =~ ^[0-9]+$ ]] || die "SWR_BUILD_NUMBER is not a number: $SWR_BUILD_NUMBER"

work=${SWR_BUILD_WORK:-${XDG_CACHE_HOME:-$HOME/.cache}/satwebreceiver-release}
out=${SWR_OUT_DIR:-$work/out}
mkdir -p "$work/sources" "$work/cargo-home" "$work/npm" "$work/target-$arch" "$out"
rm -rf "$work/src" "$work/native-$arch" "$work/stage-$arch" "$work/web-licenses"
mkdir -p "$work/src" "$work/native-$arch" "$work/stage-$arch" "$work/web-licenses"

# Sources of this commit (LF line ends whatever the configuration of the checkout).
git_repo -c core.autocrlf=false -c core.eol=lf archive "$commit" | tar -x -C "$work/src"
version=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' "$work/src/Cargo.toml")
[ -n "$version" ] || die "no version in Cargo.toml"
name=satwebreceiver-$version.$SWR_BUILD_NUMBER-linux-$arch

# Pinned native sources; changing a version means changing its checksum here and third-party.md.
fetch() { # <file> <sha256> <url>
    if ! echo "$2  $work/sources/$1" | sha256sum -c --status 2>/dev/null; then
        curl -fsSL --retry 3 -o "$work/sources/$1" "$3"
        echo "$2  $work/sources/$1" | sha256sum -c --status || die "checksum mismatch for $3"
    fi
}
fetch libusb.tar.bz2 5977fc950f8d1395ccea9bd48c06b3f808fd3c2c961b44b0c2e6e29fc3a70a85 \
    https://github.com/libusb/libusb/releases/download/v1.0.29/libusb-1.0.29.tar.bz2
fetch airspy.tar.gz fcca23911c9a9da71cebeffeba708c59d1d6401eec6eb2dd73cae35b8ea3c613 \
    https://github.com/airspy/airspyone_host/archive/refs/tags/v1.0.10.tar.gz
fetch rtlsdr.tar.gz 53d070b234507bd0eaa25ee2ec7b4e69d93a038ccf970c1390ad84162d3da5e1 \
    https://github.com/rtlsdrblog/rtl-sdr-blog/archive/aed0ea19f3a273370a13c9009b96313c75d54c7b.tar.gz

user=$(id -u):$(id -g)

# The web interface, then the licence files of the packages that end up in it.
docker run --rm --user "$user" -e HOME=/tmp -e npm_config_cache=/work/npm -e npm_config_update_notifier=false \
    -v "$work/src:/work/src" -v "$work/npm:/work/npm" -v "$work/web-licenses:/work/web-licenses" \
    -w /work/src/frontend "$node_image" bash -euc '
        npm ci --no-audit --no-fund
        npm run build
        npm ls --omit=dev --all --parseable | tail -n +2 | sort -u | while read -r dir; do
            to=/work/web-licenses/${dir#*node_modules/}
            mkdir -p "$to"
            find "$dir" -maxdepth 1 -iname "*licen[sc]e*" -exec cp {} "$to/" \;
        done'

docker build -q -t swr-release-builder -f "$repo/packaging/linux/builder.Dockerfile" "$repo/packaging/linux" >/dev/null

docker run --rm --user "$user" \
    -e SWR_BUILD_NUMBER="$SWR_BUILD_NUMBER" -e SWR_BUILD_COMMIT="$commit" -e SWR_COMMIT_DATE="$commit_date" -e SOURCE_DATE_EPOCH="$commit_time" \
    -e SWR_NAME="$name" -e SWR_TARGET="$target" -e SWR_GLIBC_MAX="$glibc_max" -e CI="${CI:-}" ${CARGO_BUILD_JOBS:+-e CARGO_BUILD_JOBS="$CARGO_BUILD_JOBS"} \
    -v "$work/src:/work/src" -v "$work/sources:/work/sources:ro" -v "$work/cargo-home:/work/cargo-home" \
    -v "$work/target-$arch:/work/target" -v "$work/native-$arch:/work/native" -v "$work/stage-$arch:/work/stage" \
    -v "$work/web-licenses:/work/web-licenses:ro" -v "$repo/packaging/linux:/work/packaging:ro" \
    swr-release-builder bash /work/packaging/build-inner.sh

# Deterministic archive, checksum, and the corresponding sources of the bundled libraries.
pack() { # <output> <directory> <member...>
    tar --sort=name --mtime="@$commit_time" --owner=0 --group=0 --numeric-owner -C "$2" -cf - "${@:3}" |
        gzip -9n > "$1"
    (cd "$(dirname "$1")" && sha256sum "$(basename "$1")" > "$(basename "$1").sha256")
}
pack "$out/$name.tar.gz" "$work/stage-$arch" "$name"
pack "$out/$name-library-sources.tar.gz" "$work/sources" libusb.tar.bz2 airspy.tar.gz rtlsdr.tar.gz

# The Debian package holds the same files; dpkg-deb comes from the builder image.
docker run --rm --user "$user" -v "$repo/scripts:/work/scripts:ro" -v "$repo/packaging:/work/packaging:ro" \
    -v "$out:/work/out" swr-release-builder bash /work/scripts/build-deb.sh "/work/out/$name.tar.gz"

echo "Artifact:        $out/$name.tar.gz"
echo "Library sources: $out/$name-library-sources.tar.gz"
cat "$out/$name.tar.gz.sha256"

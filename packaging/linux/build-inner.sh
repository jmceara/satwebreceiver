#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Runs inside the builder container; started by scripts/build-linux.sh, never by hand.
# Builds the bundled USB libraries from the pinned sources, then the application, and assembles the
# artifact directory in /work/stage/<name>.
set -euo pipefail

: "${SWR_BUILD_NUMBER:?}" "${SWR_BUILD_COMMIT:?}" "${SWR_NAME:?}" "${SWR_TARGET:?}" "${SWR_GLIBC_MAX:?}"

src=/work/src
native=/work/native
prefix=$native/prefix
jobs=${CARGO_BUILD_JOBS:-$(nproc)}
export HOME=/tmp/home CARGO_HOME=/work/cargo-home CARGO_TARGET_DIR=/work/target
mkdir -p "$HOME" "$CARGO_HOME" "$native/src" "$prefix/lib"
gcc=gcc
strip=strip
readelf=readelf
host_flags=()
if [ "$SWR_TARGET" = aarch64-unknown-linux-gnu ]; then
    # Cross build: the compiler default is plain ARMv8-A, which the Cortex-A53 of the Pi 3 runs.
    gcc=aarch64-linux-gnu-gcc
    strip=aarch64-linux-gnu-strip
    readelf=aarch64-linux-gnu-readelf
    host_flags=(--host=aarch64-linux-gnu)
    export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=$gcc CC_aarch64_unknown_linux_gnu=$gcc
fi

unpack() { # <archive> <directory>
    mkdir -p "$native/src/$2"
    tar -xf "/work/sources/$1" -C "$native/src/$2" --strip-components=1
}

# libusb (LGPL-2.1-or-later), linked dynamically so the user can replace it.
unpack libusb.tar.bz2 libusb
(
    cd "$native/src/libusb"
    ./configure --quiet "${host_flags[@]}" --prefix="$prefix" --disable-static
    make --quiet -j "$jobs"
    make --quiet install
)

# The two driver libraries look for libusb next to themselves ($ORIGIN). rtl-sdr names libusb
# without a directory (-lusb-1.0), hence the -L: a cross linker does not read LIBRARY_PATH.
cmake_flags=(
    -DCMAKE_BUILD_TYPE=Release
    -DCMAKE_C_COMPILER="$gcc"
    -DCMAKE_SKIP_RPATH=ON
    '-DCMAKE_SHARED_LINKER_FLAGS=-Wl,-rpath,$ORIGIN -L'"$prefix/lib"
)
[ ${#host_flags[@]} -eq 0 ] || cmake_flags+=(-DCMAKE_SYSTEM_NAME=Linux -DCMAKE_SYSTEM_PROCESSOR=aarch64)
export PKG_CONFIG_LIBDIR="$prefix/lib/pkgconfig"

unpack airspy.tar.gz airspy
cmake -S "$native/src/airspy" -B "$native/build-airspy" "${cmake_flags[@]}" \
    -DLIBUSB_INCLUDE_DIR="$prefix/include/libusb-1.0" -DLIBUSB_LIBRARIES="$prefix/lib/libusb-1.0.so"
cmake --build "$native/build-airspy" --target airspy -j "$jobs"
find "$native/build-airspy" -name 'libairspy.so*' -exec cp -a {} "$prefix/lib/" \;

# DETACH_KERNEL_DRIVER: the library releases a unit held by the DVB-T kernel driver, so a new
# user does not have to blacklist a module first.
unpack rtlsdr.tar.gz rtlsdr
cmake -S "$native/src/rtlsdr" -B "$native/build-rtlsdr" "${cmake_flags[@]}" -DDETACH_KERNEL_DRIVER=ON
cmake --build "$native/build-rtlsdr" --target rtlsdr -j "$jobs"
find "$native/build-rtlsdr" -name 'librtlsdr.so*' -exec cp -a {} "$prefix/lib/" \;

# The application. --target keeps RUSTFLAGS away from the build scripts.
cd "$src"
export SWR_AIRSPY_LIB_DIR="$prefix/lib" SWR_RTLSDR_LIB_DIR="$prefix/lib"
export RUSTFLAGS="-C link-arg=-Wl,-rpath,\$ORIGIN/lib -C link-arg=-Wl,-rpath-link,$prefix/lib"
features=driver-airspy,driver-rtlsdr
cargo build --release --locked --target "$SWR_TARGET" -p satwebreceiver --features "$features"

# Assembly.
stage=/work/stage/$SWR_NAME
mkdir -p "$stage/lib" "$stage/udev" "$stage/licenses/native" "$stage/licenses/rust"
cp "$CARGO_TARGET_DIR/$SWR_TARGET/release/satwebreceiver" "$stage/"
for soname in libusb-1.0.so.0 libairspy.so.0 librtlsdr.so.0; do
    cp -L "$prefix/lib/$soname" "$stage/lib/$soname"
    "$strip" --strip-unneeded "$stage/lib/$soname"
done
cp "$native/src/airspy/airspy-tools/52-airspy.rules" "$native/src/rtlsdr/rtl-sdr.rules" "$stage/udev/"
cp "$src/LICENSE" "$src/THIRD-PARTY-NOTICES.md" "$stage/licenses/"
cp "$native/src/libusb/COPYING" "$stage/licenses/native/libusb-COPYING"
cp "$native/src/airspy/libairspy/LICENSE.md" "$stage/licenses/native/libairspy-LICENSE.md"
cp "$native/src/rtlsdr/COPYING" "$stage/licenses/native/rtl-sdr-blog-COPYING"
cp "$src/packaging/linux/README.txt" "$stage/README.txt" 2>/dev/null || cp /work/packaging/README.txt "$stage/README.txt"
cp -r /work/web-licenses "$stage/licenses/web"

# Licence files of every Rust crate linked into the binary.
index=$stage/licenses/rust/INDEX.txt
echo "crate version ; licence expression ; files" > "$index"
cargo tree --locked -p satwebreceiver --features "$features" --target "$SWR_TARGET" \
    -e normal --prefix none --format '{p};{l}' | sed 's/ (\*)$//' | sort -u |
    while IFS=';' read -r package licence; do
        read -r crate version rest <<< "$package"
        case "$rest" in *"("*/*")"*) continue ;; esac # a crate of this project
        version=${version#v}
        files=()
        for dir in "$CARGO_HOME"/registry/src/*/"$crate-$version"; do
            for file in "$dir"/LICENSE* "$dir"/LICENCE* "$dir"/COPYING* "$dir"/NOTICE* "$dir"/UNLICENSE*; do
                [ -f "$file" ] || continue
                mkdir -p "$stage/licenses/rust/$crate-$version"
                cp "$file" "$stage/licenses/rust/$crate-$version/"
                files+=("$(basename "$file")")
            done
        done
        echo "$crate $version ; $licence ; ${files[*]:-none in the package}" >> "$index"
    done

# Checks: nothing needs a newer glibc than the baseline, and the drivers are really linked.
highest=$("$readelf" -W --dyn-syms "$stage/satwebreceiver" "$stage"/lib/* |
    grep -o 'GLIBC_[0-9][0-9.]*' | sed 's/GLIBC_//' | sort -uV | tail -1)
if [ "$(printf '%s\n%s\n' "$highest" "$SWR_GLIBC_MAX" | sort -V | tail -1)" != "$SWR_GLIBC_MAX" ]; then
    echo "build-inner.sh: the artifact needs glibc $highest, above $SWR_GLIBC_MAX" >&2
    exit 1
fi
needed=$("$readelf" -d "$stage/satwebreceiver" | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p' | sort)
for soname in libairspy.so.0 librtlsdr.so.0; do
    grep -qx "$soname" <<< "$needed" || { echo "build-inner.sh: the binary does not link $soname" >&2; exit 1; }
done

cat > "$stage/BUILD-INFO" <<EOF
name=$SWR_NAME
target=$SWR_TARGET
commit=$SWR_BUILD_COMMIT
commit_date=${SWR_COMMIT_DATE:-unknown}
build_number=$SWR_BUILD_NUMBER
rustc=$(rustc -V)
features=default,$features
glibc_required=$highest
glibc_minimum_supported=$SWR_GLIBC_MAX
needed=$(tr '\n' ' ' <<< "$needed")
$(cd /work/sources && sha256sum -- libusb.tar.bz2 airspy.tar.gz rtlsdr.tar.gz | sed 's/^/source_sha256=/')
EOF
echo "build-inner.sh: assembled $stage (highest glibc symbol $highest)"

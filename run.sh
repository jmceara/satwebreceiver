#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Build and run SatWebReceiver on Linux x86_64 and Linux ARM64 (Raspberry Pi OS 64-bit, Debian,
# Ubuntu). Checks the dependencies, offers to install the missing required ones (always asking
# first), builds and runs. Documentation: docs/development/setup.md.
#
# Usage: ./run.sh [command] [options]      (./run.sh help)

set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")"
ROOT="$(pwd)"

# --- Dependency list (single place; versions come from docs/development/dependencies.md) --------
NODE_MIN="24.15"                       # engines.node of the frontend
RUST_MIN="$(sed -n 's/^rust-version *= *"\([0-9.]*\)".*/\1/p' Cargo.toml | head -n 1)"
RUST_MIN="${RUST_MIN:-1.95}"
APT_BUILD_PACKAGES="build-essential pkg-config git curl"   # C toolchain, pkg-config
NVM_VERSION="v0.40.3"                  # nvm release used to install Node.js
AUTO_INSTALL=0                         # 1 after the user chose to install everything automatically
# SDR libraries, needed only when the matching driver feature is enabled (--features).
# feature|pkg-config module|apt package
SDR_LIBS=(
    "driver-airspy|libairspy|libairspy-dev"
    "driver-rtlsdr|librtlsdr|librtlsdr-dev"
    "driver-soapysdr|SoapySDR|libsoapysdr-dev"
)
# ---------------------------------------------------------------------------------------------

BIN_NAME="satwebreceiver"
RELEASE=0
TARGET=""
FEATURES=""
FEATURES_GIVEN=0
# The hardware drivers a native build includes by default when their library is installed (task 230).
DEFAULT_DRIVERS="driver-airspy driver-rtlsdr"
# The RTL-SDR library driver-rtlsdr supports: the RTL-SDR Blog build (rtl-sdr.com), scripts/install-rtlsdr-blog.sh.
RTLSDR_BLOG_TAG="V1.4.0"
COMMAND="run"
APP_ARGS=()
MISSING_REQUIRED=()
MISSING_OPTIONAL=()
APT_PACKAGES=()
INSTALL_COMMANDS=()
INSTALL_LABELS=()

usage() {
    cat <<'EOF'
Usage: ./run.sh [command] [options] [-- application arguments]

Commands:
  run        Build if needed, then start the application (default)
  build      Build the backend (and the frontend when it exists)
  test       Run the same checks as CI: format, lint and tests
  check      Check the dependencies only; installs nothing
  clean      Remove build output (the local build counter .build/ is kept)
  version    Print the version of the built application
  help       Print this help

Options:
  --release                 Release profile
  --target <linux-x64|linux-arm64>
                            Build for another Linux platform (build and check); the artifact is
                            copied to dist/<target>/
  --features <list>         Cargo features, comma separated (for example driver-airspy)
                            Without it, a native build includes the SDR drivers whose
                            library is installed (driver-airspy, driver-rtlsdr); --features "" none

Cargo features (crate app):
  Always on by default (no native library):
    driver-simulated   Simulated SDR for tests and demonstration
    driver-file        IQ file source (SigMF and raw IQ playback)
    driver-rtltcp      rtl_tcp client: RTL-SDR served over the network
    driver-spyserver   SpyServer client: Airspy SpyServer receivers over the network
  Hardware drivers (need the native library, found by pkg-config):
    driver-rtlsdr      RTL-SDR (librtlsdr, RTL-SDR Blog build; libs: scripts/install-rtlsdr-blog.sh)
    driver-airspy      Airspy and Airspy Mini (libairspy)
    driver-soapysdr    Additional devices through SoapySDR

Remote receivers need no feature beyond the defaults: add them in the web interface under
Configuration > SDR > Remote SDR sources.

Missing required dependencies are listed with the exact install command; each one runs only after
you answer "yes". Without a terminal nothing is installed and the script fails with the list.
EOF
}

die() {
    printf 'error: %s\n' "$*" >&2
    exit 1
}

info() { printf '%s\n' "$*"; }

interactive() { [ -t 0 ] && [ -t 1 ]; }

version_ge() { # version_ge <found> <required>
    [ "$(printf '%s\n%s\n' "$2" "$1" | sort -V | head -n 1)" = "$2" ]
}

# --- Argument parsing ----------------------------------------------------------------------------
parse_arguments() {
    if [ $# -gt 0 ]; then
        case "$1" in
            run | build | test | check | clean | version | help)
                COMMAND="$1"
                shift
                ;;
            -h | --help)
                COMMAND="help"
                shift
                ;;
        esac
    fi
    while [ $# -gt 0 ]; do
        case "$1" in
            --release) RELEASE=1 ;;
            --target)
                [ $# -ge 2 ] || die "--target requires a value"
                TARGET="$2"
                shift
                ;;
            --features)
                [ $# -ge 2 ] || die "--features requires a value"
                FEATURES="$2"
                FEATURES_GIVEN=1
                shift
                ;;
            --)
                shift
                APP_ARGS=("$@")
                break
                ;;
            *) die "unknown argument: $1 (try ./run.sh help)" ;;
        esac
        shift
    done
    case "$TARGET" in
        "" | linux-x64 | linux-arm64) ;;
        *) die "unsupported target '$TARGET' (linux-x64 or linux-arm64)" ;;
    esac
    if [ -n "$TARGET" ] && [ "$COMMAND" != "build" ] && [ "$COMMAND" != "check" ]; then
        die "--target applies to the build and check commands only"
    fi
}

cargo_triple() {
    case "$TARGET" in
        linux-x64) echo "x86_64-unknown-linux-gnu" ;;
        linux-arm64) echo "aarch64-unknown-linux-gnu" ;;
        *) echo "" ;;
    esac
}

# --- Platform ------------------------------------------------------------------------------------
check_platform() {
    local machine bits
    machine="$(uname -m)"
    case "$machine" in
        x86_64 | amd64 | aarch64 | arm64) ;;
        *) die "unsupported architecture '$machine': only 64-bit x86_64 and ARM64 are supported" ;;
    esac
    bits="$(getconf LONG_BIT 2>/dev/null || echo 64)"
    [ "$bits" = "64" ] || die "32-bit user space detected: install a 64-bit operating system"
}

# --- Dependency check ----------------------------------------------------------------------------
ok() { printf '  [ok]       %s\n' "$*"; }
missing_required() {
    printf '  [MISSING]  %s\n' "$1"
    MISSING_REQUIRED+=("$1")
}
missing_optional() {
    printf '  [optional] %s\n' "$1"
    MISSING_OPTIONAL+=("$1")
}

need_apt() {
    local package
    for package in "$@"; do
        case " ${APT_PACKAGES[*]:-} " in
            *" $package "*) ;;
            *) APT_PACKAGES+=("$package") ;;
        esac
    done
}

frontend_present() { [ -f frontend/package.json ]; }

feature_enabled() { # feature_enabled <name>
    case ",$FEATURES," in
        *",$1,"*) return 0 ;;
        *) return 1 ;;
    esac
}

check_dependencies() {
    info "Dependency check ($(uname -s) $(uname -m))"

    if command -v git >/dev/null 2>&1; then
        ok "git $(git --version | awk '{print $3}')"
    else
        missing_optional "git (needed for the source revision in the version string)"
        need_apt git
    fi

    local rustc_version
    if command -v rustc >/dev/null 2>&1 && command -v cargo >/dev/null 2>&1; then
        rustc_version="$(rustc --version | awk '{print $2}')"
        if version_ge "$rustc_version" "$RUST_MIN"; then
            ok "rust $rustc_version (>= $RUST_MIN)"
        else
            missing_required "rust $rustc_version is older than $RUST_MIN (run: rustup update)"
            INSTALL_LABELS+=("Update the Rust toolchain")
            INSTALL_COMMANDS+=("rustup update stable")
        fi
    else
        missing_required "rust toolchain (rustup, rustc, cargo)"
        command -v curl >/dev/null 2>&1 || need_apt curl
        INSTALL_LABELS+=("Install the Rust toolchain with the official rustup installer")
        INSTALL_COMMANDS+=("curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal")
    fi

    if command -v cc >/dev/null 2>&1 || command -v gcc >/dev/null 2>&1; then
        ok "C compiler $( (cc --version 2>/dev/null || gcc --version) | head -n 1)"
    else
        missing_required "C compiler (required by the bundled SQLite)"
        need_apt build-essential
    fi

    if command -v pkg-config >/dev/null 2>&1; then
        ok "pkg-config $(pkg-config --version)"
    else
        missing_required "pkg-config"
        need_apt pkg-config
    fi

    check_node
    check_sdr_libraries
    check_cross_toolchain
}

# Loads nvm into this shell when it is installed (a non-interactive shell does not read ~/.bashrc).
load_nvm() {
    local dir="${NVM_DIR:-$HOME/.nvm}"
    [ -s "$dir/nvm.sh" ] || return 0
    export NVM_DIR="$dir"
    set +u
    # shellcheck disable=SC1091
    . "$NVM_DIR/nvm.sh"
    # Prefer an installed Node 24 over an older system Node.
    nvm use 24 >/dev/null 2>&1 || true
    set -u
}

# Node.js comes from nvm: the distribution package is older than NODE_MIN (Debian 13 ships 20).
queue_node_install() {
    command -v curl >/dev/null 2>&1 || need_apt curl
    INSTALL_LABELS+=("Install Node.js 24 for the current user with nvm $NVM_VERSION")
    INSTALL_COMMANDS+=("export NVM_DIR=\"\$HOME/.nvm\"; [ -s \"\$NVM_DIR/nvm.sh\" ] || curl -fsSo- https://raw.githubusercontent.com/nvm-sh/nvm/$NVM_VERSION/install.sh | bash; . \"\$NVM_DIR/nvm.sh\"; nvm install 24; nvm alias default 24")
}

check_node() {
    local node_version required="optional"
    # Node.js is needed only to build the frontend, once the frontend project exists.
    frontend_present && required="required"
    load_nvm
    if command -v node >/dev/null 2>&1 && command -v npm >/dev/null 2>&1; then
        node_version="$(node --version | sed 's/^v//')"
        if version_ge "$node_version" "$NODE_MIN"; then
            ok "node $node_version, npm $(npm --version) (>= $NODE_MIN)"
        elif [ "$required" = "required" ]; then
            missing_required "node $node_version is older than $NODE_MIN (Node.js 24 LTS is needed)"
            queue_node_install
        else
            missing_optional "node $node_version is older than $NODE_MIN (needed once the frontend exists)"
        fi
    elif [ "$required" = "required" ]; then
        missing_required "node >= $NODE_MIN and npm (frontend build)"
        queue_node_install
    else
        missing_optional "node >= $NODE_MIN and npm (needed once the frontend exists)"
    fi
}

# Without --features, a native build includes each default driver whose library pkg-config finds,
# so a receiver plugged into the computer is detected; a missing one is offered through apt-get
# (explicit yes) and a declined one leaves its driver out. --features (even "") keeps the choice
# explicit.
feature_listed() { case ",$2," in *",$1,"*) return 0 ;; *) return 1 ;; esac; }

select_default_drivers() {
    [ "$FEATURES_GIVEN" -eq 0 ] && [ -z "$TARGET" ] || return 0
    local entry feature module package included=""
    for entry in "${SDR_LIBS[@]}"; do
        IFS='|' read -r feature module package <<<"$entry"
        case " $DEFAULT_DRIVERS " in *" $feature "*) ;; *) continue ;; esac
        if command -v pkg-config >/dev/null 2>&1 && pkg-config --exists "$module"; then
            included="${included:+$included,}$feature"
            # Library already present: the udev rules and the DVB-T blacklist may still be missing.
            if [ "$feature" = "driver-rtlsdr" ] && [ "$(uname -s)" = "Linux" ] \
                && ! ls /etc/udev/rules.d/*rtl*sdr*.rules >/dev/null 2>&1 \
                && interactive && confirm "RTL-SDR udev rules are not installed; install them and release the unit from the DVB-T driver now (administrator rights)?"; then
                bash ./scripts/install-rtlsdr-blog.sh --access-only || true
            fi
        elif interactive && command -v apt-get >/dev/null 2>&1; then
            info "SDR driver $feature needs $module, not installed"
            if [ "$feature" = "driver-rtlsdr" ]; then
                if confirm "Build and install the RTL-SDR Blog library $RTLSDR_BLOG_TAG (rtl-sdr.com) now (removes the distribution's librtlsdr, administrator rights)?"; then
                    bash ./scripts/install-rtlsdr-blog.sh                         && pkg-config --exists "$module"                         && included="${included:+$included,}$feature"
                fi
            elif confirm "Install the package $package now (apt-get, administrator rights)?"; then
                if [ "$(id -u)" -eq 0 ]; then apt-get install -y "$package"; else sudo apt-get install -y "$package"; fi                     && pkg-config --exists "$module"                     && included="${included:+$included,}$feature"
            fi
            feature_listed "$feature" "$included" || info "SDR driver $feature not included"
        else
            info "SDR driver $feature not included: $module is not installed"
        fi
    done
    FEATURES="$included"
    if [ -n "$FEATURES" ]; then
        info "SDR drivers included: $FEATURES (their libraries are installed; --features \"\" builds without them)"
    else
        info "No SDR driver included: no driver library is installed"
    fi
}

check_sdr_libraries() {
    local entry feature module package
    for entry in "${SDR_LIBS[@]}"; do
        IFS='|' read -r feature module package <<<"$entry"
        feature_enabled "$feature" || continue
        if command -v pkg-config >/dev/null 2>&1 && pkg-config --exists "$module"; then
            ok "$module $(pkg-config --modversion "$module") (feature $feature)"
        else
            missing_required "$module (feature $feature)"
            if [ "$feature" = "driver-rtlsdr" ]; then
                INSTALL_LABELS+=("Build and install the RTL-SDR Blog library $RTLSDR_BLOG_TAG (rtl-sdr.com; removes the distribution's librtlsdr, needs administrator rights)")
                INSTALL_COMMANDS+=("bash ./scripts/install-rtlsdr-blog.sh")
            else
                need_apt "$package"
            fi
        fi
    done
}

check_cross_toolchain() {
    local triple
    triple="$(cargo_triple)"
    [ -n "$triple" ] || return 0
    if command -v rustup >/dev/null 2>&1 && rustup target list --installed | grep -qx "$triple"; then
        ok "rust target $triple"
    else
        missing_required "rust target $triple"
        INSTALL_LABELS+=("Add the Rust target $triple")
        INSTALL_COMMANDS+=("rustup target add $triple")
    fi
    if [ "$TARGET" = "linux-arm64" ] && [ "$(uname -m)" != "aarch64" ]; then
        if command -v aarch64-linux-gnu-gcc >/dev/null 2>&1; then
            ok "cross linker aarch64-linux-gnu-gcc"
        else
            missing_required "cross linker aarch64-linux-gnu-gcc"
            need_apt gcc-aarch64-linux-gnu
        fi
        if [ -n "$FEATURES" ] && [ -z "${SWR_ARM64_SYSROOT:-}" ]; then
            missing_required "ARM64 sysroot with the SDR libraries (SWR_ARM64_SYSROOT; defined by task 138)"
        fi
    fi
}

# --- Installation with confirmation --------------------------------------------------------------
confirm() { # confirm <question>; returns 0 only on an explicit yes
    local answer
    [ "$AUTO_INSTALL" -eq 1 ] && return 0
    read -r -p "$1 [y/N] " answer || return 1
    case "$answer" in
        y | Y | yes | YES | Yes) return 0 ;;
        *) return 1 ;;
    esac
}

apt_command() {
    local prefix=""
    [ "$(id -u)" -eq 0 ] || prefix="sudo "
    printf '%sapt-get install -y %s' "$prefix" "${APT_PACKAGES[*]}"
}

offer_installation() {
    if [ ${#MISSING_REQUIRED[@]} -eq 0 ]; then
        return 0
    fi
    info ""
    info "Missing required items:"
    printf '  - %s\n' "${MISSING_REQUIRED[@]}"

    local has_apt=0
    [ ${#APT_PACKAGES[@]} -gt 0 ] && has_apt=1
    if [ $has_apt -eq 0 ] && [ ${#INSTALL_COMMANDS[@]} -eq 0 ]; then
        die "install the items above and run again"
    fi
    if ! interactive; then
        die "no terminal: nothing was installed. Install the items above and run again"
    fi

    local index
    if confirm "Install everything above automatically, without asking again? (n = confirm each step)"; then
        AUTO_INSTALL=1
    fi
    if [ $has_apt -eq 1 ] && command -v apt-get >/dev/null 2>&1; then
        info ""
        info "Install system packages (needs administrator rights):"
        info "  $(apt_command)"
        if confirm "Run this command?"; then
            if [ "$(id -u)" -eq 0 ]; then
                apt-get install -y "${APT_PACKAGES[@]}"
            else
                sudo apt-get install -y "${APT_PACKAGES[@]}"
            fi
        else
            die "required packages not installed"
        fi
    elif [ $has_apt -eq 1 ]; then
        die "no apt-get on this system: install these packages with your package manager: ${APT_PACKAGES[*]}"
    fi
    for index in "${!INSTALL_COMMANDS[@]}"; do
        info ""
        info "${INSTALL_LABELS[$index]}:"
        info "  ${INSTALL_COMMANDS[$index]}"
        if confirm "Run this command?"; then
            # rustup installs into ~/.cargo/bin, which this shell may not have on its path yet.
            bash -c '[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"; eval "$1"' _ "${INSTALL_COMMANDS[$index]}"
        else
            die "required item not installed"
        fi
    done
    if [ -f "$HOME/.cargo/env" ]; then
        # shellcheck disable=SC1091
        . "$HOME/.cargo/env"
    fi
    MISSING_REQUIRED=()
    MISSING_OPTIONAL=()
    APT_PACKAGES=()
    INSTALL_COMMANDS=()
    INSTALL_LABELS=()
    info ""
    info "Checking again after the installation"
    check_dependencies
    [ ${#MISSING_REQUIRED[@]} -eq 0 ] || die "required items are still missing"
}

ensure_dependencies() {
    check_dependencies
    offer_installation
}

# --- Build ---------------------------------------------------------------------------------------
cargo_args() {
    local args=(--locked)
    [ $RELEASE -eq 1 ] && args+=(--release)
    [ -n "$FEATURES" ] && args+=(--features "$FEATURES")
    printf '%s\n' "${args[@]}"
}

# Sizes the Node heap from the memory of the machine (RAM + swap, minus a reserve for the system),
# so the frontend build neither hits the default limit on small boards nor starves them.
# A caller-provided NODE_OPTIONS with a heap setting is respected.
node_heap_options() {
    case "${NODE_OPTIONS:-}" in *max-old-space-size*) return 0 ;; esac
    [ -r /proc/meminfo ] || return 0
    local ram_mb swap_mb heap
    ram_mb=$(awk '/^MemTotal:/ {print int($2/1024)}' /proc/meminfo)
    swap_mb=$(awk '/^SwapTotal:/ {print int($2/1024)}' /proc/meminfo)
    [ -n "$ram_mb" ] || return 0
    heap=$((ram_mb + swap_mb - 300))
    [ $heap -gt 4096 ] && heap=4096
    [ $heap -lt 512 ] && heap=512
    if [ $((ram_mb + swap_mb)) -lt 1800 ]; then
        info "Warning: low memory (${ram_mb} MB RAM, ${swap_mb} MB swap); the frontend build may run out of memory. Add swap, for example: sudo fallocate -l 2G /swapfile && sudo chmod 600 /swapfile && sudo mkswap /swapfile && sudo swapon /swapfile" >&2
    fi
    export NODE_OPTIONS="${NODE_OPTIONS:-} --max-old-space-size=$heap"
    info "Node heap limit set to ${heap} MB"
}

frontend_build() {
    frontend_present || return 0
    local stamp="frontend/dist/.build-stamp"
    if [ -f "$stamp" ] && [ -z "$(find frontend -path frontend/node_modules -prune -o -path frontend/dist -prune -o -type f -newer "$stamp" -print -quit)" ]; then
        info "Frontend is up to date"
        return 0
    fi
    info "Building the frontend"
    node_heap_options
    (cd frontend && npm ci && npm run build)
    touch "$stamp"
}

build() {
    local triple args
    triple="$(cargo_triple)"
    mapfile -t args < <(cargo_args)
    frontend_build
    if [ -n "$triple" ]; then
        info "Building the backend for $triple"
        # A separate target directory keeps cross builds from mixing with the host build output.
        CARGO_TARGET_DIR="$ROOT/target/cross" cargo build --workspace "${args[@]}" --target "$triple"
        local profile="debug"
        [ $RELEASE -eq 1 ] && profile="release"
        mkdir -p "dist/$TARGET"
        cp "target/cross/$triple/$profile/$BIN_NAME" "dist/$TARGET/"
        info "Artifact: dist/$TARGET/$BIN_NAME"
    else
        info "Building the backend"
        cargo build --workspace "${args[@]}"
    fi
}

binary_path() {
    local profile="debug"
    [ $RELEASE -eq 1 ] && profile="release"
    printf '%s/target/%s/%s' "$ROOT" "$profile" "$BIN_NAME"
}

print_version() {
    local binary
    binary="$(binary_path)"
    [ -x "$binary" ] || die "the application is not built yet (run ./run.sh build)"
    "$binary" --version
}

run_tests() {
    cargo fmt --all --check
    cargo clippy --workspace --all-targets --locked -- -D warnings
    cargo test --workspace --locked
    if frontend_present; then
        (cd frontend && npm ci && npm run lint && npm run typecheck && npm test)
    fi
}

clean() {
    cargo clean
    rm -rf frontend/dist dist
    info "Cleaned (the local build counter .build/ was kept)"
}

main() {
    parse_arguments "$@"
    if [ "$COMMAND" = "help" ]; then
        usage
        return 0
    fi
    check_platform
    # rustup installs into ~/.cargo/bin, which a shell that started before the installation (or
    # one that never read the profile) does not have on its path.
    if [ -f "$HOME/.cargo/env" ]; then
        # shellcheck disable=SC1091
        . "$HOME/.cargo/env"
    fi
    case "$COMMAND" in
        check)
            check_dependencies
            if [ ${#MISSING_REQUIRED[@]} -gt 0 ]; then
                info ""
                info "Missing required items: ${#MISSING_REQUIRED[@]}. Nothing was installed."
                return 1
            fi
            ;;
        version) print_version ;;
        clean) clean ;;
        build)
            select_default_drivers
            ensure_dependencies
            build
            [ -n "$TARGET" ] || print_version
            ;;
        test)
            select_default_drivers
            ensure_dependencies
            run_tests
            ;;
        run)
            select_default_drivers
            ensure_dependencies
            build
            print_version
            # The dev profile is unoptimized: its demodulator cannot keep up with a live receiver.
            [ $RELEASE -eq 1 ] || info "Note: development build; live reception can lose samples. Use --release to receive."
            exec "$(binary_path)" "${APP_ARGS[@]}"
            ;;
    esac
}

main "$@"

#!/usr/bin/env bash
#
# REAA installer - Termux and regular Linux.
#
# Supported: Termux, Debian/Ubuntu/Kali/Mint (apt), Arch/Manjaro (pacman),
# Fedora/RHEL (dnf), openSUSE (zypper), Alpine (apk), Void (xbps).
#
# Installs every dependency REAA needs, verifies each one actually landed,
# builds the project, and wires up a `ra` command so typing `ra` from
# anywhere launches the menu.

set -uo pipefail

RED='\033[0;31m'; GREEN='\033[0;32m'; YELLOW='\033[0;33m'; BOLD='\033[1m'; NC='\033[0m'
ok()   { echo -e "${GREEN}[✓]${NC} $1"; }
warn() { echo -e "${YELLOW}[!]${NC} $1"; }
fail() { echo -e "${RED}[✗]${NC} $1"; }
step() { echo -e "\n${BOLD}== $1 ==${NC}"; }

FAILED=0
# Oldest rustc (1.X) the dependency tree is known to build with.
MIN_RUST_MINOR=80

echo -e "${BOLD}${RED}"
cat <<'EOF'
========================================
      R E A A   I N S T A L L E R
========================================
EOF
echo -e "${NC}"

is_termux() { [[ "${PREFIX:-}" == *"com.termux"* ]]; }

# --- Work out where we are ---
step "Checking environment"
PM=""
if is_termux; then
    PM="termux"
    ok "Running inside Termux ($PREFIX)"
else
    if [[ "$(uname -s)" != "Linux" ]]; then
        fail "REAA's installer supports Termux and Linux only (this is $(uname -s))."
        exit 1
    fi
    for candidate in apt-get pacman dnf zypper apk xbps-install; do
        if command -v "$candidate" >/dev/null 2>&1; then
            PM="$candidate"
            break
        fi
    done
    if [[ -z "$PM" ]]; then
        fail "No supported package manager found (apt, pacman, dnf, zypper, apk, xbps)."
        echo "    Install these by hand, then re-run: rust (>= 1.$MIN_RUST_MINOR), a C compiler, java (JRE 8+), curl, unzip, adb"
        exit 1
    fi
    DISTRO="$( . /etc/os-release 2>/dev/null; echo "${PRETTY_NAME:-unknown distro}" )"
    ok "Linux: $DISTRO (package manager: $PM, arch: $(uname -m))"
fi

# Root helper for package installs (not needed in Termux).
SUDO=""
if [[ "$PM" != "termux" && "$(id -u)" -ne 0 ]]; then
    if command -v sudo >/dev/null 2>&1; then
        SUDO="sudo"
    elif command -v doas >/dev/null 2>&1; then
        SUDO="doas"
    else
        fail "Need root to install packages. Install sudo, or run this script as root."
        exit 1
    fi
fi

# Pick up an existing rustup install before we check for Rust.
[[ -f "$HOME/.cargo/env" ]] && . "$HOME/.cargo/env"

rust_ok() {
    command -v cargo >/dev/null 2>&1 || return 1
    command -v rustc >/dev/null 2>&1 || return 1
    local minor
    minor="$(rustc --version | awk '{print $2}' | cut -d. -f2)"
    [[ "${minor:-0}" -ge "$MIN_RUST_MINOR" ]]
}

# --- Package installation ---
step "Installing packages"
case "$PM" in
    termux)
        pkg update -y && pkg upgrade -y
        pkg install -y rust openjdk-17 wget curl unzip git termux-api \
            || warn "Some packages failed to install - the verification step below will say which"
        ;;
    apt-get)
        $SUDO apt-get update
        $SUDO apt-get install -y build-essential curl wget unzip git default-jre-headless adb \
            || warn "Some packages failed to install - the verification step below will say which"
        ;;
    pacman)
        $SUDO pacman -S --needed --noconfirm base-devel curl wget unzip git jre-openjdk-headless android-tools rust \
            || warn "pacman failed - if it says files weren't found, run 'sudo pacman -Syu' once and re-run this script"
        ;;
    dnf)
        $SUDO dnf install -y gcc make curl wget unzip git java-17-openjdk-headless android-tools cargo rust \
            || warn "Some packages failed to install - the verification step below will say which"
        ;;
    zypper)
        $SUDO zypper --non-interactive install gcc make curl wget unzip git java-17-openjdk-headless android-tools cargo rust \
            || warn "Some packages failed to install - the verification step below will say which"
        ;;
    apk)
        $SUDO apk add build-base curl wget unzip git openjdk17-jre-headless android-tools cargo rust \
            || warn "Some packages failed to install - the verification step below will say which"
        ;;
    xbps-install)
        $SUDO xbps-install -Sy base-devel curl wget unzip git openjdk17-jre android-tools cargo rust \
            || warn "Some packages failed to install - the verification step below will say which"
        ;;
esac

# Distro Rust is sometimes too old (Debian/Ubuntu especially). Fall back to rustup.
if ! rust_ok && [[ "$PM" != "termux" ]]; then
    warn "Rust is missing or older than 1.$MIN_RUST_MINOR - installing a current one with rustup (into ~/.cargo, no root needed)"
    if curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal; then
        [[ -f "$HOME/.cargo/env" ]] && . "$HOME/.cargo/env"
    else
        fail "rustup install failed - install Rust from https://rustup.rs yourself, then re-run this script"
    fi
fi

# --- Verify each dependency actually landed ---
step "Verifying dependencies"
check_cmd() {
    if command -v "$1" >/dev/null 2>&1; then
        ok "$1 found: $(command -v "$1")"
    else
        fail "$1 NOT found"
        FAILED=1
    fi
}
check_cmd rustc
check_cmd cargo
check_cmd java
check_cmd unzip
check_cmd curl
if [[ "$PM" == "termux" ]]; then
    check_cmd termux-open
else
    check_cmd cc
    if command -v adb >/dev/null 2>&1; then
        ok "adb found: $(command -v adb)"
    else
        warn "adb not found - REAA's 'install APK' step won't work until you install android-tools (everything else will)"
    fi
fi

if ! rust_ok && command -v rustc >/dev/null 2>&1; then
    fail "rustc $(rustc --version | awk '{print $2}') is older than 1.$MIN_RUST_MINOR - update Rust (rustup update) and re-run"
    FAILED=1
fi

if [[ $FAILED -eq 1 ]]; then
    fail "One or more dependencies are missing. Fix the failures above and re-run this script."
    exit 1
fi

echo "  rustc:  $(rustc --version)"
echo "  java:   $(java -version 2>&1 | head -n1)"

# apktool bundles an x86-64 aapt2; other CPUs need the system one.
case "$(uname -m)" in
    x86_64|amd64) ;;
    *) warn "CPU is $(uname -m): if 'build' fails inside aapt2, install your distro's aapt2 package (Termux: pkg install aapt2)" ;;
esac

# --- Storage permission (Termux only) ---
if [[ "$PM" == "termux" ]]; then
    step "Storage permission"
    if [[ -d "$HOME/storage" ]]; then
        ok "Shared storage already linked at ~/storage"
    else
        warn "Requesting storage access - approve the prompt Android shows you"
        termux-setup-storage
        sleep 2
        if [[ -d "$HOME/storage" ]]; then
            ok "Shared storage linked at ~/storage"
        else
            warn "~/storage not found yet - if the prompt was dismissed, re-run 'termux-setup-storage' manually later"
        fi
    fi
fi

# --- Vendor jars (apktool, uber-apk-signer) ---
step "Fetching vendor tools"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$SCRIPT_DIR" || exit 1
mkdir -p vendor

download() { # url dest
    if command -v curl >/dev/null 2>&1; then
        curl -fL --retry 3 -o "$2" "$1"
    else
        wget -q --show-progress -O "$2" "$1"
    fi
}

fetch_jar() {
    local name="$1" url="$2"
    if [[ -f "vendor/$name" ]]; then
        ok "vendor/$name already present, skipping download"
        return
    fi
    echo "Downloading $name..."
    if download "$url" "vendor/$name"; then
        local size
        size=$(stat -c%s "vendor/$name" 2>/dev/null || wc -c < "vendor/$name")
        if [[ "$size" -lt 100000 ]]; then
            fail "$name downloaded but looks too small ($size bytes) - the URL may be stale"
            rm -f "vendor/$name"
            FAILED=1
        else
            local hash
            hash=$(sha256sum "vendor/$name" | awk '{print $1}')
            ok "$name downloaded ($size bytes)"
            echo "    SHA-256: $hash"
            echo "    Cross-check this against the file's release page before trusting it blindly."
        fi
    else
        fail "Failed to download $name from $url"
        echo "    Check the project's releases page for the current URL and place the jar in vendor/ manually."
        rm -f "vendor/$name"
        FAILED=1
    fi
}

fetch_jar "apktool.jar" "https://bitbucket.org/iBotPeaches/apktool/downloads/apktool_2.9.3.jar"
fetch_jar "uber-apk-signer.jar" "https://github.com/patrickfav/uber-apk-signer/releases/download/v1.3.0/uber-apk-signer-1.3.0.jar"

if [[ $FAILED -eq 1 ]]; then
    fail "Vendor tool setup had problems - see above. You can fix vendor/ by hand and re-run this script, it will skip jars that already exist."
fi

# Install the jars to a fixed location so 'ra' can find them no matter
# what directory it's run from (it's a symlink on PATH, not something
# you cd into first).
REAA_VENDOR_HOME="$HOME/.reaa/vendor"
mkdir -p "$REAA_VENDOR_HOME"
for jar in vendor/*.jar; do
    [[ -f "$jar" ]] || continue
    cp -f "$jar" "$REAA_VENDOR_HOME/"
done
ok "Vendor jars installed to $REAA_VENDOR_HOME (this is where 'ra' looks for them, from any directory)"

# --- Build ---
step "Building REAA (this can take a while on first run)"
if cargo build --release; then
    ok "Build succeeded"
else
    fail "cargo build failed - see the errors above. Share them if you want help fixing it."
    exit 1
fi

BIN_PATH="$SCRIPT_DIR/target/release/reaa"
if [[ ! -x "$BIN_PATH" ]]; then
    fail "Expected binary not found at $BIN_PATH"
    exit 1
fi
ok "Binary built: $BIN_PATH"

# --- Launcher command: typing 'ra' anywhere runs REAA ---
step "Setting up 'ra' launcher command"
if [[ "$PM" == "termux" ]]; then
    LAUNCH_DIR="$PREFIX/bin"
else
    LAUNCH_DIR="$HOME/.local/bin"
    mkdir -p "$LAUNCH_DIR"
fi
LAUNCHER="$LAUNCH_DIR/ra"
ln -sf "$BIN_PATH" "$LAUNCHER"
chmod +x "$BIN_PATH"

case ":$PATH:" in
    *":$LAUNCH_DIR:"*) ;;
    *)
        warn "$LAUNCH_DIR isn't on your PATH - adding it to your shell startup file"
        for rc in "$HOME/.bashrc" "$HOME/.zshrc"; do
            if [[ "$rc" == */.bashrc || -f "$rc" ]]; then
                grep -qF '# added by REAA' "$rc" 2>/dev/null \
                    || echo 'export PATH="$HOME/.local/bin:$PATH"  # added by REAA' >> "$rc"
            fi
        done
        export PATH="$LAUNCH_DIR:$PATH"
        echo "    (fish users: run 'fish_add_path ~/.local/bin')"
        ;;
esac

if command -v ra >/dev/null 2>&1; then
    ok "'ra' is now on your PATH -> $(command -v ra)"
else
    warn "'ra' was linked at $LAUNCHER but isn't resolving yet - open a new terminal (or 'source ~/.bashrc') and try again"
fi

step "Done"
echo -e "${GREEN}${BOLD}REAA is installed. Type 'ra' in any terminal to launch it.${NC}"
echo "Vendor jars:  $REAA_VENDOR_HOME (used automatically, from any directory)"
echo "Pipeline log: will appear as reaa_pipeline.log in whatever folder you run 'ra' from"
echo "AI assistant: start llama-server first, then 'export REAA_LLM_URL=http://127.0.0.1:<port>' if it isn't on 8080"

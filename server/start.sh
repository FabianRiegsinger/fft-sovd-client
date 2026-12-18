#!/usr/bin/env bash
# Builds and starts the local SOVD test server (Eclipse OpenSOVD with demo ECUs).
# Works on Linux and macOS. Needs rustup (https://rustup.rs); the pinned Rust
# toolchain is installed automatically on the first build.
#
#   server/start.sh                 # http://127.0.0.1:7690/sovd
#   server/start.sh --port 8080
#   server/start.sh --host 0.0.0.0  # reachable from other machines
#   server/start.sh --step-ms 200   # faster simulated flashing
#   server/start.sh --help
#
# Stop it with Ctrl+C.

set -euo pipefail

SERVER_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BIN="$SERVER_DIR/target/release/fft-sovd-testserver"

if ! command -v cargo >/dev/null 2>&1; then
    # rustup installs into ~/.cargo/bin, which may not be on PATH yet.
    if [ -x "$HOME/.cargo/bin/cargo" ]; then
        export PATH="$HOME/.cargo/bin:$PATH"
    else
        echo "Rust is not installed. Install it with:" >&2
        echo "  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh" >&2
        echo "then open a new terminal and run this script again." >&2
        exit 1
    fi
fi

if ! command -v rustup >/dev/null 2>&1; then
    echo "Warning: rustup not found. This server needs Rust 1.100.0;" >&2
    echo "the build fails on older toolchains." >&2
fi

if [ "$(uname -s)" = "Linux" ] && ! command -v cc >/dev/null 2>&1; then
    echo "No C compiler/linker found. On Ubuntu run: sudo apt install build-essential" >&2
    exit 1
fi
if [ "$(uname -s)" = "Darwin" ] && ! xcode-select -p >/dev/null 2>&1; then
    echo "Xcode command line tools are missing. Run: xcode-select --install" >&2
    exit 1
fi

echo "Building the test server (the first build takes a few minutes)..."
(cd "$SERVER_DIR" && cargo build --release --locked)

exec "$BIN" "$@"

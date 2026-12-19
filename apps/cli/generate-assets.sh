#!/usr/bin/env bash
# Writes the man pages and shell completions that the CLI zips ship into
# apps/cli/generated/, using the fft-sovd binary given as $1 (default: a
# fresh release build).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
bin="${1:-}"
if [[ -z "$bin" ]]; then
  cargo build --release -p fft-sovd-cli --manifest-path "$here/../../Cargo.toml"
  bin="$here/../../target/release/fft-sovd"
fi
out="$here/generated"
rm -rf "$out"
mkdir -p "$out/man" "$out/completions"
"$bin" --no-config man --dir "$out/man" > /dev/null
"$bin" --no-config completions bash > "$out/completions/fft-sovd.bash"
"$bin" --no-config completions zsh > "$out/completions/_fft-sovd"
"$bin" --no-config completions fish > "$out/completions/fft-sovd.fish"
"$bin" --no-config completions powershell > "$out/completions/fft-sovd.ps1"
echo "Generated $(ls "$out/man" | wc -l | tr -d ' ') man pages and 4 completion scripts in $out"

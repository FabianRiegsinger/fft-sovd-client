#!/usr/bin/env bash
# Signs Windows executables with the certificate in WINDOWS_CERTIFICATE
# (base64 .pfx) and WINDOWS_CERTIFICATE_PASSWORD. Does nothing without it.
#
#   sign-windows.sh <file.exe>...
set -euo pipefail

if [ -z "${WINDOWS_CERTIFICATE:-}" ]; then
    echo "sign-windows: no WINDOWS_CERTIFICATE, skipping"
    exit 0
fi

PFX="$RUNNER_TEMP/cert.pfx"
echo "$WINDOWS_CERTIFICATE" | base64 --decode > "$PFX"
trap 'rm -f "$PFX"' EXIT
SIGNTOOL=$(ls "/c/Program Files (x86)/Windows Kits/10/bin/"*/x64/signtool.exe | sort -V | tail -n1)
for f in "$@"; do
    "$SIGNTOOL" sign /f "$(cygpath -w "$PFX")" /p "${WINDOWS_CERTIFICATE_PASSWORD:-}" \
        /fd sha256 /tr http://timestamp.digicert.com /td sha256 "$(cygpath -w "$f")"
    "$SIGNTOOL" verify /pa "$(cygpath -w "$f")"
done

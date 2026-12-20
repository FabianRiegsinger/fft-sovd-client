#!/usr/bin/env bash
# Signs a macOS binary with the Developer ID from the APPLE_* secrets, or
# notarizes a zip (--notarize). Does nothing when APPLE_CERTIFICATE is unset,
# so unsigned builds keep working.
#
#   sign-macos.sh <binary>           codesign with hardened runtime
#   sign-macos.sh --notarize <zip>   submit to Apple and wait
set -euo pipefail

if [ -z "${APPLE_CERTIFICATE:-}" ]; then
    echo "sign-macos: no APPLE_CERTIFICATE, skipping"
    exit 0
fi

if [ "${1:-}" = "--notarize" ]; then
    if [ -z "${APPLE_ID:-}" ] || [ -z "${APPLE_PASSWORD:-}" ] || [ -z "${APPLE_TEAM_ID:-}" ]; then
        echo "sign-macos: APPLE_ID, APPLE_PASSWORD or APPLE_TEAM_ID missing, not notarizing"
        exit 0
    fi
    xcrun notarytool submit "$2" --apple-id "$APPLE_ID" --password "$APPLE_PASSWORD" \
        --team-id "$APPLE_TEAM_ID" --wait
    exit 0
fi

KEYCHAIN="$RUNNER_TEMP/fft-signing.keychain-db"
if [ ! -f "$KEYCHAIN" ]; then
    KC_PASS=$(openssl rand -hex 16)
    echo "$APPLE_CERTIFICATE" | base64 --decode > "$RUNNER_TEMP/cert.p12"
    security create-keychain -p "$KC_PASS" "$KEYCHAIN"
    security set-keychain-settings -lut 3600 "$KEYCHAIN"
    security unlock-keychain -p "$KC_PASS" "$KEYCHAIN"
    security import "$RUNNER_TEMP/cert.p12" -k "$KEYCHAIN" -P "${APPLE_CERTIFICATE_PASSWORD:-}" \
        -T /usr/bin/codesign
    security set-key-partition-list -S apple-tool:,apple: -s -k "$KC_PASS" "$KEYCHAIN" >/dev/null
    security list-keychains -d user -s "$KEYCHAIN" $(security list-keychains -d user | tr -d '"')
    rm -f "$RUNNER_TEMP/cert.p12"
fi
codesign --force --options runtime --timestamp --sign "$APPLE_SIGNING_IDENTITY" "$1"
codesign --verify --verbose "$1"

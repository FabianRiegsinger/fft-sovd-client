#!/usr/bin/env bash
# End-to-end checks against the local OpenSOVD test server (server/):
# the sovd-client gateway tests on the mock topology, then real flashes with
# the CLI and the exit codes scripts rely on.
#
#   .github/scripts/e2e.sh <testserver binary> <fft-sovd binary>
set -euo pipefail

SERVER=$1
CLI=$2
WORK=$(mktemp -d)
PIDS=()
cleanup() {
    for p in "${PIDS[@]}"; do kill "$p" 2>/dev/null || true; done
    rm -rf "$WORK"
}
trap cleanup EXIT

start() { # port, extra args...
    local port=$1
    shift
    "$SERVER" --port "$port" "$@" >"$WORK/server-$port.log" 2>&1 &
    PIDS+=($!)
    for _ in $(seq 1 50); do
        curl -fsS "http://127.0.0.1:$port/sovd/version-info" >/dev/null 2>&1 && return 0
        sleep 0.2
    done
    echo "server on port $port did not start" >&2
    cat "$WORK/server-$port.log" >&2
    return 1
}

expect_exit() { # code, description, command...
    local want=$1 what=$2
    shift 2
    set +e
    "$@" >"$WORK/out.txt" 2>&1
    local got=$?
    set -e
    if [ "$got" != "$want" ]; then
        echo "FAIL: $what: exit $got, expected $want" >&2
        cat "$WORK/out.txt" >&2
        exit 1
    fi
    echo "ok: $what (exit $got)"
}

echo "== gateway tests (mock topology)"
start 7701 --mock-only
SOVD_TEST_ROOT=http://127.0.0.1:7701/sovd cargo test -p sovd-client --test opensovd_gateway

echo "== CLI against demo ECUs"
start 7702 --step-ms 20
URL=(--url http://127.0.0.1:7702/sovd --no-config)
head -c 20000 /dev/urandom >"$WORK/fw.bin"
head -c 20000 /dev/urandom >"$WORK/fw-fail.bin"
printf ':0400000001020304F2\n:00000001FF\n' >"$WORK/app.hex"
printf ':0400000001020304F3\n:00000001FF\n' >"$WORK/bad.hex"

expect_exit 0 "flash --dry-run" "$CLI" "${URL[@]}" flash "$WORK/app.hex" -t tcu --dry-run
grep -q "nothing was sent" "$WORK/out.txt"
expect_exit 2 "missing updates collection" "$CLI" "${URL[@]}" flash "$WORK/fw.bin" -t bcm --updates-on apps/nowhere
expect_exit 0 "flash bcm" "$CLI" "${URL[@]}" flash "$WORK/fw.bin" -t bcm --require-version-change
expect_exit 0 "flash valid Intel HEX to tcu" "$CLI" "${URL[@]}" flash "$WORK/app.hex" -t tcu
expect_exit 2 "invalid Intel HEX is refused" "$CLI" "${URL[@]}" flash "$WORK/bad.hex" -t tcu
expect_exit 5 "server-side flash failure" "$CLI" "${URL[@]}" flash "$WORK/fw-fail.bin" -t bcm
expect_exit 6 "wrong version afterwards" "$CLI" "${URL[@]}" flash "$WORK/fw.bin" -t bcm --expect-version 0.0.0-never
expect_exit 3 "no server" "$CLI" --url http://127.0.0.1:7709/sovd --no-config --timeout 2 info
expect_exit 0 "flash --json" "$CLI" "${URL[@]}" --json flash "$WORK/fw.bin" -t tcu
grep -q '"stage":"completed"' "$WORK/out.txt"

echo "== one flash per ECU across processes"
start 7703 --step-ms 300
SLOW=(--url http://127.0.0.1:7703/sovd --no-config)
export FFT_SOVD_LOCK_DIR="$WORK/locks"
"$CLI" "${SLOW[@]}" flash "$WORK/fw.bin" -t bcm >"$WORK/first.txt" 2>&1 &
FIRST=$!
sleep 1
expect_exit 7 "second flash of the same ECU" "$CLI" "${SLOW[@]}" flash "$WORK/fw.bin" -t bcm
grep -q "already being flashed" "$WORK/out.txt"
wait "$FIRST"
expect_exit 0 "flash again once the first finished" "$CLI" "${URL[@]}" flash "$WORK/fw.bin" -t bcm

echo "all end-to-end checks passed"

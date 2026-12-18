# Local SOVD test server

A local [Eclipse OpenSOVD](https://github.com/eclipse-opensovd/opensovd) server
with demo ECUs, so you can try fft-sovd-client end to end (connect, read data
and faults, flash) without a vehicle. It is built from the OpenSOVD server
library (`opensovd-core`, pinned to the same commit as
`docker/opensovd-gateway`) plus a simulated flashing provider.

## Start

Linux (Ubuntu 22.04+) or macOS, with [rustup](https://rustup.rs) installed:

```sh
server/start.sh
```

The first run downloads the pinned Rust toolchain (1.100.0) and builds the
server, which takes a few minutes. Then it listens on
`http://127.0.0.1:7690/sovd`. Enter that URL in the app's Connect screen.
Stop it with Ctrl+C.

Options (also settable as environment variables):

| Option | Env | Default | |
| --- | --- | --- | --- |
| `--host` | `SOVD_HOST` | `127.0.0.1` | `0.0.0.0` to reach it from other machines |
| `--port` | `SOVD_PORT` | `7690` | |
| `--step-ms` | `SOVD_STEP_MS` | `600` | pause between simulated flashing steps |
| `--blocks` | `SOVD_BLOCKS` | `8` | simulated flash blocks per ECU |
| `--mock-only` | `SOVD_MOCK_ONLY` | off | serve only the `opensovd-gateway --mock` entities |

Build prerequisites: Ubuntu needs `build-essential`; macOS needs the Xcode
command line tools (`xcode-select --install`).

## What it serves

| Entity | Kind | Data | Faults | Flashable |
| --- | --- | --- | --- | --- |
| `ecu` | component | 8 (voltage, temperature, sw/hw ids) | 2 | yes, as a target |
| `gateway` | component | 7 | none | yes, as a target |
| `bcm` (Body Control Module) | component | sw.version, hw ids, voltage, interior temperature | 2 | yes, `sw.version` changes after flashing |
| `tcu` (Telematics Control Unit) | component | sw.version, hw ids, voltage, signal strength | 1 | yes, `sw.version` changes after flashing |
| `update-example` | app | | | default upload target in the app |

`ecu`, `gateway`, the apps `engine_control`, `diagnostics`, `ota_manager` and
the areas come unchanged from OpenSOVD's mock topology. `bcm` and `tcu` are
added here, in the new area `body` and the existing `network`.

## Flashing

The flow is the one OpenSOVD implements and the client uses:

1. `POST /apps/update-example/bulk-data/updates` uploads the file (any
   entity's `bulk-data` works; they share one in-memory store).
2. `POST /updates` registers the manifest; the target file is
   `bulk-data://updates/<file name>`.
3. `PUT /updates/{id}/prepare`, then `PUT /updates/{id}/execute` (or
   `PUT /updates/{id}/automated`), each polled through `GET /updates/{id}/status`.

Prepare checks that the file exists, is not empty and matches its
`sha256:<hex>` signature. Execute simulates a programming session, erase,
block writes, checksum and reset, with progress and step text. When it
completes, the target's `sw.version` (for `bcm` and `tcu`) becomes the update
name.

To test failures:

- a file whose name contains `fail` (e.g. `firmware_fail.bin`) fails halfway
  through writing;
- a wrong signature fails in prepare.

Any file works as a package, e.g. `head -c 500000 /dev/urandom > fw.bin`.

Notes and guesses:

- Everything is kept in memory; restarting the server forgets uploads and
  updates and resets versions.
- An update id can only be registered once per server run (OpenSOVD answers
  `409 update-id-exists`). To flash the same file again, set another update id
  in the app's advanced options, or restart the server.
- The flashing steps are simulated; a real ECU flash goes through a diagnostic
  adapter (for example OpenSOVD's Classic Diagnostic Adapter over UDS).

## Client integration tests

```sh
server/start.sh --mock-only
SOVD_TEST_ROOT=http://127.0.0.1:7690/sovd cargo test -p sovd-client --test opensovd_gateway
```

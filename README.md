# fft-sovd-client

Free and open source SOVD (ISO 17978) client with a desktop UI for diagnostics
and flashing, built in Rust with [Tauri 2](https://v2.tauri.app). It targets
[Eclipse OpenSOVD](https://github.com/eclipse-opensovd/opensovd) gateways and servers.

## Layout

| Path | What it is |
| --- | --- |
| `crates/sovd-client` | Reusable SOVD HTTP client library (`sovd_client`) |
| `apps/cli` | Standalone command line client `fft-sovd`, no GUI needed |
| `apps/desktop/src-tauri` | Tauri backend (`fft-sovd-client-desktop`): commands that wrap the client |
| `apps/desktop/src` | Frontend: Svelte 5 + TypeScript + Vite, no UI framework |
| `server` | Local OpenSOVD test server with demo ECUs: `server/start.sh` ([details](server/README.md)) |

## Develop

Prerequisites: Rust 1.92+, Node 20+, and the
[Tauri system dependencies](https://v2.tauri.app/start/prerequisites/) for your OS.

```sh
cd apps/desktop
npm install
npm run tauri dev      # run the app with hot reload
npm run tauri build    # build an installer
```

Checks:

```sh
cargo clippy --workspace --all-targets
cargo test --workspace
cd apps/desktop && npm run check
```

Lints follow OpenSOVD ADR 0001 (clippy pedantic, no `unwrap` outside tests,
checked indexing and arithmetic).

## Command line client (no GUI)

`fft-sovd` uses the same client crate as the desktop app and runs on any
machine without a desktop session, e.g. a test bench or CI runner.

```sh
cargo run -p fft-sovd-cli -- --help
cargo build --release -p fft-sovd-cli      # binary at target/release/fft-sovd

fft-sovd -u http://localhost:7690/sovd info
fft-sovd list components
fft-sovd entity components/hpc
fft-sovd data list components/hpc --category identData
fft-sovd data read components/hpc/ecu1 vin
fft-sovd faults list components/hpc --status state=active --json

# Flash: upload, register, prepare, execute, with progress lines (Ctrl-C stops waiting)
fft-sovd flash ecu-fw.bin --target ecu \
  --upload-to apps/ota_manager --updates-on apps/ota_manager
```

`--url` and `--token` can also come from `FFT_SOVD_URL` and `FFT_SOVD_TOKEN`.
`--json` prints machine-readable output for scripts.

## Ubuntu 22.04 LTS and later

Install the Tauri system libraries once:

```sh
sudo apt-get install -y libwebkit2gtk-4.1-dev libgtk-3-dev \
  libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev patchelf file libfuse2
```

Then `cd apps/desktop && npm ci && npx tauri build` produces a `.deb` and an
AppImage under `target/release/bundle/`. Linux bundle settings live in
`apps/desktop/src-tauri/tauri.linux.conf.json`.

The CLI builds as a static binary with no library dependencies:

```sh
rustup target add x86_64-unknown-linux-musl && sudo apt-get install -y musl-tools
cargo build --release -p fft-sovd-cli --target x86_64-unknown-linux-musl
cargo install cargo-deb && cargo deb -p fft-sovd-cli --target x86_64-unknown-linux-musl --no-build
```

CI (`.github/workflows/linux.yml`) builds everything on Ubuntu 22.04, so the
packages use glibc 2.35 and install on 22.04, 24.04 and later. Each run uploads
the CLI tarball and `.deb`, plus the desktop `.deb` and AppImage, as workflow
artifacts; pushing a `v*` tag attaches them to a GitHub release.

## Conventions

- Tauri commands live in `src-tauri/src/commands/<area>.rs`, are `async`, and
  return `Result<T, CommandError>`; the error reaches the frontend as `{ kind, message }`.
- Progress for long-running work is sent as events named `sovd://<area>/<event>`.
- Frontend calls go through the typed wrappers in `src/lib/api.ts`.
- A new screen is `src/views/<Name>.svelte` plus one entry in `src/lib/nav.ts`.

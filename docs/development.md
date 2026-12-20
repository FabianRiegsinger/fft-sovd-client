# Development

## Layout

| Path | What it is |
| --- | --- |
| `crates/sovd-client` | Reusable SOVD HTTP client library (`sovd_client`) |
| `crates/fft-core` | Shared by app and CLI: settings, batch and block sets, the activity log, and the per-ECU flash lock (`flash_lock`: one flash per server and ECU across all processes) |
| `apps/cli` | Standalone command line client `fft-sovd`, no GUI needed |
| `apps/desktop/src-tauri` | Tauri backend (`fft-sovd-client-desktop`): commands that wrap the client |
| `apps/desktop/src` | Frontend: Svelte 5 + TypeScript + Vite, no UI framework |
| `server` | Local OpenSOVD test server with demo ECUs: `server/start.sh` ([details](../server/README.md)) |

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
cd apps/desktop && npm run check && npm test
```

End to end against the local test server (what CI's "End-to-end" job runs:
the OpenSOVD gateway tests, real flashes with the CLI, exit codes and the
one-flash-per-ECU lock):

```sh
(cd server && cargo build --release) && cargo build -p fft-sovd-cli
.github/scripts/e2e.sh server/target/release/fft-sovd-testserver target/debug/fft-sovd
```

Lints follow OpenSOVD ADR 0001 (clippy pedantic, no `unwrap` outside tests,
checked indexing and arithmetic).

## Ubuntu 22.04 LTS and later

Install the Tauri system libraries once:

```sh
sudo apt-get install -y libwebkit2gtk-4.1-dev libgtk-3-dev \
  libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev patchelf file libfuse2
```

Then `cd apps/desktop && npm ci && npx tauri build` produces a `.deb` and an
AppImage under `target/release/bundle/`. Linux bundle settings live in
`apps/desktop/src-tauri/tauri.linux.conf.json`.

The CLI builds as a static binary with no library dependencies;
`apps/cli/generate-assets.sh` then writes the man pages and completions that
go into its zip:

```sh
rustup target add x86_64-unknown-linux-musl && sudo apt-get install -y musl-tools
cargo build --release -p fft-sovd-cli --target x86_64-unknown-linux-musl
apps/cli/generate-assets.sh target/x86_64-unknown-linux-musl/release/fft-sovd
```

## Windows 10/11

Install the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/#windows)
(Microsoft C++ Build Tools, WebView2 ships with Windows 11), then
`cd apps\desktop && npm ci && npx tauri build --bundles nsis` produces
`target\release\bundle\nsis\fft-sovd-client_<version>_x64-setup.exe`. The CLI
is `cargo build --release -p fft-sovd-cli`; CI adds
`RUSTFLAGS=-C target-feature=+crt-static` so `fft-sovd.exe` needs no VC++
runtime. Tokens go to the Windows Credential Manager.

CI (`.github/workflows/ci.yml`) builds the Linux packages on Ubuntu 22.04, so
they use glibc 2.35 and install on 22.04, 24.04 and later, builds universal
(Apple silicon + Intel) macOS bundles on `macos-latest`, and builds the
Windows installer on `windows-latest`, where it also runs clippy and the
tests. A "Dependency audit" job runs `cargo audit` and `npm audit`;
Dependabot opens weekly update PRs. Each run uploads the CLI zips (Linux, macOS, Windows), the
desktop `.deb`, AppImage, `.dmg`, zipped `.app` and Windows `-setup.exe` as
workflow artifacts.

### Releases

Every successful build of `main` publishes a GitHub release with all of those
files plus `SHA256SUMS.txt`:

- If no release exists yet for the app version (`version` in
  `apps/desktop/src-tauri/tauri.conf.json`, which must match both
  `Cargo.toml` files), CI creates release `v<version>` and marks it Latest. To
  ship a new version, bump the three version fields and merge to `main`.
- Otherwise CI replaces the `edge` pre-release with the newest build of `main`.
- Pushing a `v*` tag that matches the app version also creates that release.

Every file gets a GitHub build provenance attestation; check one with
`gh attestation verify <file> -R FabianRiegsinger/fft-sovd-client`.

### Code signing

Builds are unsigned until these repository secrets exist (Settings > Secrets
and variables > Actions); then CI signs without other changes:

| Secret | Used for |
| --- | --- |
| `APPLE_CERTIFICATE` | Developer ID Application certificate, `.p12` as base64 |
| `APPLE_CERTIFICATE_PASSWORD` | its password |
| `APPLE_SIGNING_IDENTITY` | e.g. `Developer ID Application: Name (TEAMID)` |
| `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID` | notarization (app-specific password) |
| `WINDOWS_CERTIFICATE` | code signing certificate, `.pfx` as base64 |
| `WINDOWS_CERTIFICATE_PASSWORD` | its password |

The app bundle is signed and notarized by Tauri; the CLI binaries by
`.github/scripts/sign-macos.sh` and `sign-windows.sh`. Release notes say
whether a platform was signed.

## Conventions

- Tauri commands live in `src-tauri/src/commands/<area>.rs`, are `async`, and
  return `Result<T, CommandError>`; the error reaches the frontend as `{ kind, message }`.
- Progress for long-running work is sent as events named `sovd://<area>/<event>`.
- Frontend calls go through the typed wrappers in `src/lib/api.ts`.
- The app is one window (`src/App.svelte`): server bar on top, then three panels:
  components (`views/ComponentList.svelte`), the selected component's details,
  data and faults (`views/ComponentDetail.svelte`) and flashing (`views/Flash.svelte`).
  Shared state (connection, components, selection) is in `src/lib/connection.svelte.ts`.
- Every app feature has a CLI twin; `src/lib/api.ts` names it next to each call.

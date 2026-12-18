# fft-sovd-client

Free and open source SOVD (ISO 17978) client with a desktop UI for diagnostics
and flashing, built in Rust with [Tauri 2](https://v2.tauri.app). It targets
[Eclipse OpenSOVD](https://github.com/eclipse-opensovd/opensovd) gateways and servers.

## Layout

| Path | What it is |
| --- | --- |
| `crates/sovd-client` | Reusable SOVD HTTP client library (`sovd_client`) |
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

## Conventions

- Tauri commands live in `src-tauri/src/commands/<area>.rs`, are `async`, and
  return `Result<T, CommandError>`; the error reaches the frontend as `{ kind, message }`.
- Progress for long-running work is sent as events named `sovd://<area>/<event>`.
- Frontend calls go through the typed wrappers in `src/lib/api.ts`.
- A new screen is `src/views/<Name>.svelte` plus one entry in `src/lib/nav.ts`.

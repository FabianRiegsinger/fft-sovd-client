# fft-sovd-client

Free and open source SOVD (ISO 17978) client with a desktop UI for diagnostics
and flashing, built in Rust with [Tauri 2](https://v2.tauri.app). It targets
[Eclipse OpenSOVD](https://github.com/eclipse-opensovd/opensovd) gateways and servers.

## Layout

| Path | What it is |
| --- | --- |
| `crates/sovd-client` | Reusable SOVD HTTP client library (`sovd_client`) |
| `crates/fft-core` | Shared by app and CLI: file locations and the activity log |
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

### Install

- **Ubuntu / Debian:** download `fft-sovd-cli_*_amd64.deb` from a
  [release](https://github.com/FabianRiegsinger/fft-sovd-client/releases) (or the
  `fft-sovd-cli-linux-x86_64` artifact of a CI run) and
  `sudo apt install ./fft-sovd-cli_*_amd64.deb`.
- **Any x86_64 Linux:** unpack `fft-sovd-<version>-x86_64-linux.tar.gz`; it
  holds one static binary with no library dependencies.
- **macOS:** unpack `fft-sovd-<version>-universal-macos.tar.gz` (Apple silicon
  and Intel) and move `fft-sovd` onto your `PATH`; it is unsigned, so run
  `xattr -d com.apple.quarantine fft-sovd` once.
- **From source (Linux, macOS):** `cargo install --path apps/cli`, or
  `cargo build --release -p fft-sovd-cli` (binary at `target/release/fft-sovd`).

The .deb also installs man pages (`man fft-sovd`, `man fft-sovd-flash`, one
per command) and completions for bash, zsh and fish. With the tarball or a
source build, set them up from the binary itself:

```sh
source <(fft-sovd completions bash)                       # ~/.bashrc
fft-sovd completions zsh > ~/.zfunc/_fft-sovd             # a dir on $fpath
fft-sovd completions fish > ~/.config/fish/completions/fft-sovd.fish
fft-sovd man --dir ~/.local/share/man/man1                # then: man fft-sovd
```

### Connect

| Option | Env | Default | |
| --- | --- | --- | --- |
| `-u`, `--url` | `FFT_SOVD_URL` | `connection.url` setting, else `http://localhost:7690/sovd` | Server root; the SOVD version is discovered from its version-info |
| `-s`, `--server NAME` | `FFT_SOVD_SERVER` | none | Use a saved server: its URL, token and flash targets become the defaults |
| `--no-discover` | | off | Treat `--url` as the versioned base URI (e.g. `.../sovd/v1`) |
| `--token` | `FFT_SOVD_TOKEN` | `connection.token` setting | Bearer token sent with every request |
| `--timeout` | | `connection.timeoutSecs` setting, else `30` | Request timeout in seconds |
| `--json` | | off | Print JSON instead of tables |
| `-v`, `--verbose` | | off | More output (for `flash`: requests, hashes, status changes, timings) |
| `--log-file [PATH]` | `FFT_SOVD_LOG_FILE` | off | Append to the activity log (see below) |
| `--no-config` | | off | Ignore the settings file |

Options work before or after the command. No server at hand? Start the local
test server with `server/start.sh` (see [server/README.md](server/README.md)).

Save the servers you use, each with its own token and flash targets, and pick
one by name. The desktop app shows the same list on its connect screen and in
Settings:

```sh
fft-sovd servers add bench http://10.0.0.5:7690/sovd --token "$TOKEN"
fft-sovd servers add mock http://127.0.0.1:7690/sovd --upload-to apps/ota_manager --updates-on apps/ota_manager
fft-sovd servers list
fft-sovd --server bench overview
```

### Commands

Entities are written as `kind/id[/sub...]`, with kind `components`, `apps`,
`areas` or `functions` (short: `c`, `a`, `f`), e.g. `components/hpc/ecu1`.

| Command | What it does |
| --- | --- |
| `fft-sovd info` | SOVD versions and top-level collections the server offers |
| `fft-sovd overview` (alias `status`) | Every component with its software version and fault count (the app's component list and fault total) |
| `fft-sovd list components\|apps\|areas [--tag T]` | List entities of one kind |
| `fft-sovd entity ENTITY` | What one entity offers (data, faults, updates, ...) |
| `fft-sovd children ENTITY [subcomponents\|hosts\|contains]` | Direct children of an entity |
| `fft-sovd sw-version COMPONENT` | Installed software version (`sw.version`), e.g. `fft-sovd sw-version bcm` |
| `fft-sovd data list ENTITY [--category C] [--group G] [--tag T]` | Data resources (categories: `identData`, `currentData`, `storedData`, `sysInfo`, `x-...`) |
| `fft-sovd data read ENTITY ID [--schema]` | Current value of one data resource, as JSON |
| `fft-sovd data values ENTITY [--category C] [--watch [SECS]]` | Every data value as one table (the app's data table); `--watch` re-reads every SECS (default 2) until Ctrl-C, like the app's Live switch |
| `fft-sovd faults list ENTITY [--severity N] [--scope S] [--status key=value]` | Faults (DTCs) |
| `fft-sovd faults get ENTITY CODE` | One fault with its environment data |
| `fft-sovd faults clear ENTITY CODE...` / `--all [--scope S]` | Clear (delete) faults on the ECU; the app's Faults section has the same Clear buttons |
| `fft-sovd operations list ENTITY` | Operations (routines) the entity offers: id, name, sync/async |
| `fft-sovd operations run ENTITY ID [--param k=v]... [--params JSON] [--no-wait]` | Run one and wait for its result (Ctrl-C stops it); exit code 1 when it fails |
| `fft-sovd operations status|stop ENTITY ID EXEC` | Follow or stop an asynchronous run |
| `fft-sovd flash PACKAGE -t TARGET [--upload-to ENTITY] [...]` | Upload, register, prepare and execute an update |
| `fft-sovd batch PLAN.json [--dry-run] [--continue-on-error] [--no-version-check]` | Flash several ECUs in one run from a plan file (see [Batch flashing](#batch-flashing)) |
| `fft-sovd snapshot COMPONENT [-o FILE\|DIR]` | Everything about one entity (offers, software version, all data values, faults) as one JSON document; the app's Export button writes the same |
| `fft-sovd diff BEFORE [AFTER] [--entity ENTITY] [--exit-code]` | What changed between two snapshots, or since BEFORE (read the entity now): software version, data values, faults, offers. The app's Compare button does the same |
| `fft-sovd bulk-data list\|download\|upload\|delete [--on ENTITY]` | Files an entity stores (uploaded packages, logs) by category; `delete CATEGORY --all` cleans up old uploads. The app's Files section does the same |
| `fft-sovd updates list\|show ID\|delete ID...\|prune [--on ENTITY]` | Updates registered on the server; `prune` deletes completed and failed ones |
| `fft-sovd config show\|get\|set\|reset\|path` | Settings shared with the desktop app |
| `fft-sovd completions bash\|zsh\|fish\|powershell\|elvish` / `fft-sovd man [--dir DIR]` | Shell completions and man pages, generated from the same definitions as `--help` |
| `fft-sovd log show [-n N] [--category K] [--source app\|cli] [--grep TEXT] [--follow]` | Read the activity log the app and the CLI write; `log path` prints where it is |

`fft-sovd --help` explains the workflow, entity paths and environment
variables; `fft-sovd <command> --help` explains each command with examples.

### Examples

```sh
export FFT_SOVD_URL=http://127.0.0.1:7690/sovd   # local test server

fft-sovd info
fft-sovd list components
fft-sovd entity components/bcm
fft-sovd data list components/bcm --category identData
fft-sovd overview
fft-sovd data read components/bcm sw.version
fft-sovd data values components/ecu --watch
fft-sovd faults list components/bcm --status state=active --json
```

### Flash

```sh
head -c 500000 /dev/urandom > fw.bin
fft-sovd flash fw.bin --target bcm --upload-to apps/update-example
```

| Flash option | Default | |
| --- | --- | --- |
| `-t`, `--target` | required | Component the package is flashed to |
| `--upload-to` | `flash.uploadTo` setting (`apps/update-example`) | Entity whose `bulk-data` receives the file |
| `--category` | `flash.category` setting (`updates`) | Bulk-data category to upload into |
| `--updates-on` | vehicle level | Entity that holds the `updates` collection; on the OpenSOVD gateway `--mock` use the same app as `--upload-to` (e.g. `apps/ota_manager`) |
| `--id` / `--name` | unique id from the file name / the id | Update id and display name |
| `--automated` / `--stepwise` | `flash.mode` setting (stepwise) | One `automated` call, or `prepare` + `execute` |
| `--poll-ms` | `1000` | Status poll interval |
| `--phase-timeout` | none | Give up on a phase after this many seconds |
| `--no-version-check` | off | Skip reading the target's `sw.version` before and after |
| `-v`, `--verbose` | off | Also print every request, the package hash, each status change and phase timings |

Without `--json`, the target's software version is printed before and after
flashing, as the desktop app shows it.

Progress is printed as one line per stage change or 10 % step; with `--json`
every progress event is one JSON object per line:

```json
{"stage":"executing","overallPercent":62.5,"stagePercent":40.0,"message":"Writing block 3/8","bytesSent":null,"bytesTotal":null,"entities":[{"entity":"bcm","status":"inProgress","progress":40}],"updateId":"fw.bin-1766093400000"}
```

Events also carry `elapsedMs` (since the flow started); verbose lines are extra
events with a `detail` field, whose other fields repeat the last progress.
`stage` is one of `hashing`, `uploading`, `registering`, `preparing`,
`executing`, `completed`, `failed`, `cancelled`. Ctrl-C stops waiting; the
server may still finish the update.

### Batch flashing

A plan file flashes several ECUs one after the other. Package paths are
relative to the plan file; every option can be set per step, under `defaults`,
or left to the settings (`flash.*`):

```json
{
  "name": "Line 3 end-of-line",
  "continueOnError": false,
  "defaults": { "uploadTo": "apps/update-example", "mode": "automated" },
  "steps": [
    { "package": "bcm-2.0.bin", "target": "bcm", "expectVersion": "2.0" },
    { "package": "tcu-1.1.bin", "target": "tcu", "pollMs": 250, "phaseTimeoutSecs": 300 }
  ]
}
```

Step and default keys: `uploadTo`, `category`, `updatesOn`, `mode`
(`automated` or `stepwise`), `pollMs`, `phaseTimeoutSecs`; steps also take
`expectVersion` (checked against `sw.version` after flashing unless
`--no-version-check`).

```sh
fft-sovd batch plan.json --dry-run   # check files and show what would run
fft-sovd batch plan.json             # flash; stops at the first failure
fft-sovd batch plan.json --continue-on-error --json > run.ndjson
```

After a failure the remaining steps are reported as `skipped` unless
`continueOnError` is set. With `--json` every event is one line with a `kind`:
`stepStarted`, `progress` (the flash event above), `stepFinished` (status
`completed`, `failed`, `cancelled` or `skipped`, with `before`/`after`
versions) and `finished` (the whole report). Exit code 1 when any step did not
complete. Each step is written to the activity log.

In the app, the Batch card under Flash does the same: **Add to batch** takes
the package and target from the flash form, **Open…** / **Save…** read and
write plan files (packages next to the plan are stored relative), and each
step shows its progress, the version before and after, or why it failed.

### Settings (shared with the app)

The desktop app's Settings (Cmd+, on macOS, Ctrl+, on Linux and Windows, or the
gear button) and the CLI use one file, `settings.json`:

| OS | File |
| --- | --- |
| macOS | `~/Library/Application Support/dev.fft.sovd-client/settings.json` |
| Linux | `~/.config/dev.fft.sovd-client/settings.json` |
| Windows | `%APPDATA%\dev.fft.sovd-client\settings.json` |

`FFT_SOVD_CONFIG` points at another file. The CLI takes its defaults from it:
`connection.url`, `connection.token`, `connection.timeoutSecs`, the `flash.*`
values (upload entity, category, updates entity, mode, poll interval, phase
timeout, version check) and `logging.*`. Flags and environment variables
always win; `--no-config` ignores the file.

```sh
fft-sovd config show
fft-sovd config set connection.url http://10.0.0.5:7690/sovd
fft-sovd config set flash.mode automated      # --stepwise overrides it per run
fft-sovd config get flash.uploadTo
fft-sovd config reset
```

With these defaults a flash needs only the package and the target:
`fft-sovd flash fw.bin -t bcm`.

#### Tokens in the Keychain / keyring

Tokens saved through `fft-sovd config set connection.token`, `fft-sovd servers
add --token` or the app's Settings do not stay in `settings.json`: they go to
the macOS Keychain, or on Linux to the Secret Service (GNOME Keyring,
KWallet), under the service `fft-sovd-client`. The file then holds a
reference such as `keyring:default` or `keyring:server/lab`, which the app and
the CLI both resolve when connecting. Removing a token or a saved server
deletes its keyring entry.

Where no keyring is available (e.g. a headless server without a Secret
Service), the token stays in the file and the CLI prints a warning. To keep
tokens in the file on purpose, `fft-sovd config set connection.keyring false`
or set `FFT_SOVD_NO_KEYRING=1`. A plain token already in the file moves to
the keyring the next time the settings are saved.

### Activity log (profiling)

The desktop app writes everything it does to a plain text log: every
connection and request with its duration and result, every flash step with the
verbose details, and per flash run a profile line with the time spent in each
stage and the upload throughput:

```text
2026-12-19T00:20:09.463Z app  [profile] fw.bin-1797639606450 completed after 3.012 s: hashing 1 ms, uploading 1 ms (300000 bytes, 300.00 MB/s), registering 2 ms, preparing 1.004 s, executing 2.004 s
```

| OS | File |
| --- | --- |
| macOS | `~/Library/Logs/dev.fft.sovd-client/fft-sovd-client.log` |
| Linux | `~/.local/share/dev.fft.sovd-client/logs/fft-sovd-client.log` |
| Windows | `%LOCALAPPDATA%\dev.fft.sovd-client\logs\fft-sovd-client.log` |

The flash panel shows the file and opens its folder. The CLI logs the same way
with `--log-file` (into the app's file), `--log-file PATH`, or on every run
with the setting `logging.cli`; lines are marked
`app` or `cli`. Past 5 MB the file moves to `fft-sovd-client.log.1`.

Read it back in the app with the Activity drawer (pulse button in the top bar,
Cmd+L on macOS, Ctrl+L elsewhere), which refreshes every 2 seconds and filters
by kind, writer and text, or from a terminal:

```sh
fft-sovd log show -n 100                  # last 100 entries
fft-sovd log show --category profile      # one line per flash run with stage timings
fft-sovd log show --source cli --grep bcm
fft-sovd log show --follow                # watch a flash the app is running
fft-sovd log show --json | jq -r 'select(.category=="profile") | .text'
```

### Exit codes and output

- Exit code `0` on success, `1` on any error. Errors go to stderr as `error: ...`.
- Tables go to stdout. With `--json`, stdout carries only JSON (pretty-printed
  for queries, one object per line for `flash`), so it can be piped into `jq`
  or parsed by another program.

### Integrate the CLI into an existing application

Copy this prompt into your coding assistant (Claude Code or similar), opened
in the application you want to extend. Fill in the parts in `<...>`.

````text
Integrate the `fft-sovd` command line tool into this application so it can
read diagnostics from and flash ECUs over SOVD (ISO 17978).

About the tool:
- `fft-sovd` is a standalone binary (Linux x86_64 static build, .deb, or built
  from https://github.com/FabianRiegsinger/fft-sovd-client with
  `cargo build --release -p fft-sovd-cli`). Do not reimplement SOVD; call the binary.
- Server URL comes from `--url` or the env var FFT_SOVD_URL
  (default http://localhost:7690/sovd); a bearer token from `--token` or
  FFT_SOVD_TOKEN. Prefer the env vars so the token never shows in process lists.
- Always pass `--json`. stdout is then pure JSON; errors go to stderr as
  `error: ...`; exit code 0 means success, 1 means failure.
- Entities are `kind/id[/sub...]`, kind = components | apps | areas | functions.
- Commands:
  - `fft-sovd info --json`
  - `fft-sovd list components|apps|areas --json` -> array of {id, name, href, tags?}
  - `fft-sovd entity <entity> --json` -> the entity's capabilities
  - `fft-sovd data list <entity> [--category identData|currentData|storedData|sysInfo] --json`
  - `fft-sovd overview --json` -> [{id, name, swVersion, faults}] (null = not reported / no faults resource)
  - `fft-sovd faults clear <entity> <code>...|--all --json` -> {cleared: [codes]}
  - `fft-sovd operations run <entity> <id> --json` -> {status: completed|failed|running, execution?, parameters?, error?, elapsedMs}
  - `fft-sovd data read <entity> <data-id> --json` -> {id, data, errors?}
  - `fft-sovd data values <entity> --json` -> [{id, name, category, value?, error?}] (with `--watch`: one compact array per line)
  - `fft-sovd faults list <entity> [--status state=active] --json`
  - `fft-sovd faults get <entity> <code> --json`
  - `fft-sovd flash <file> --target <component> --upload-to <entity>
     [--updates-on <entity>] [--automated] [--phase-timeout <s>] --json`
    streams one JSON object per line while it runs:
    {stage, overallPercent, stagePercent, message, bytesSent, bytesTotal,
     entities: [{entity, status: pending|inProgress|failed|completed, progress}],
     updateId}
    stage: hashing | uploading | registering | preparing | executing |
    completed | failed | cancelled. Sending SIGINT stops waiting.
- Run `fft-sovd --help` and `fft-sovd <command> --help` to confirm options
  before relying on them.

What I want:
- <e.g. a "Diagnostics" service/module that lists components, reads data and faults>
- <e.g. a "Flash ECU" action with a progress bar fed by the flash JSON lines>
- Configuration: path to the fft-sovd binary, server URL and token, read from
  <this app's config mechanism>.

Requirements:
- Wrap the CLI in one small adapter module (spawn process, pass args as an
  array, never through a shell; parse JSON; map non-zero exit + stderr to a
  typed error). The rest of the app talks only to that adapter.
- Read the flash output line by line as it arrives and report progress;
  support cancelling by sending SIGINT to the child process.
- Apply a timeout to every call except flash.
- Add tests for the adapter that use a fake `fft-sovd` script returning
  canned JSON, so tests run without a SOVD server.
- Follow this codebase's existing language, style, error handling and
  dependency conventions. Explain where you put things when done.
````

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

CI (`.github/workflows/ci.yml`) builds the Linux packages on Ubuntu 22.04, so
they use glibc 2.35 and install on 22.04, 24.04 and later, and builds universal
(Apple silicon + Intel), unsigned macOS bundles on `macos-latest`. Each run uploads
the CLI tarballs and `.deb`, the desktop `.deb`, AppImage, `.dmg` and zipped
`.app` as workflow artifacts.

### Releases

Every successful build of `main` publishes a GitHub release with all of those
files plus `SHA256SUMS.txt`:

- If no release exists yet for the app version (`version` in
  `apps/desktop/src-tauri/tauri.conf.json`, which must match both
  `Cargo.toml` files), CI creates release `v<version>` and marks it Latest. To
  ship a new version, bump the three version fields and merge to `main`.
- Otherwise CI replaces the `edge` pre-release with the newest build of `main`.
- Pushing a `v*` tag that matches the app version also creates that release.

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

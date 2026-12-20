# Command line client `fft-sovd`

`fft-sovd` uses the same client crate as the desktop app and runs on any
machine without a desktop session, e.g. a test bench or CI runner.

## Install

The CLI ships as one zip per platform on each
[release](https://github.com/FabianRiegsinger/fft-sovd-client/releases) (and as
the `fft-sovd-cli-*` artifacts of a CI run):

- **Linux (any x86_64 distribution):** `fft-sovd-<version>-x86_64-linux.zip`
  holds one static binary with no library dependencies.
- **macOS:** `fft-sovd-<version>-universal-macos.zip` (Apple silicon and
  Intel). It is unsigned, so run `xattr -d com.apple.quarantine fft-sovd` once.
- **Windows:** `fft-sovd-<version>-x86_64-windows.zip` holds `fft-sovd.exe`,
  which needs no runtime installed. It is unsigned; if SmartScreen warns,
  choose More info > Run anyway, or unblock it with `Unblock-File fft-sovd.exe`.
- **From source:** `cargo install --path apps/cli`, or
  `cargo build --release -p fft-sovd-cli` (binary at `target/release/fft-sovd`).

Unzip and move `fft-sovd` (`fft-sovd.exe`) onto your `PATH`, e.g.:

```sh
unzip fft-sovd-*-x86_64-linux.zip -d fft-sovd && sudo install fft-sovd/fft-sovd /usr/local/bin/
```

The Linux and macOS zips also hold man pages (`man/`, one per command) and
completions for bash, zsh, fish and PowerShell (`completions/`); the Windows
zip holds the PowerShell completion. Copy them where your shell looks, or
generate them from the binary itself:

```sh
source <(fft-sovd completions bash)                       # ~/.bashrc
fft-sovd completions zsh > ~/.zfunc/_fft-sovd             # a dir on $fpath
fft-sovd completions fish > ~/.config/fish/completions/fft-sovd.fish
fft-sovd man --dir ~/.local/share/man/man1                # then: man fft-sovd
```

```powershell
fft-sovd completions powershell | Out-String | Invoke-Expression   # in $PROFILE
```

## Connect

| Option | Env | Default | |
| --- | --- | --- | --- |
| `-u`, `--url` | `FFT_SOVD_URL` | `connection.url` setting, else `http://localhost:7690/sovd` | Server root; the SOVD version is discovered from its version-info |
| `-s`, `--server NAME` | `FFT_SOVD_SERVER` | none | Use a saved server: its URL, token and flash targets become the defaults |
| `--no-discover` | | off | Treat `--url` as the versioned base URI (e.g. `.../sovd/v1`) |
| `--token` | `FFT_SOVD_TOKEN` | `connection.token` setting | Bearer token sent with every request |
| `--timeout` | | `connection.timeoutSecs` setting, else `30` | Request timeout in seconds |
| `--ca-cert PEM` | `FFT_SOVD_CA_CERT` | `connection.caCert` setting | Extra CA certificates to trust (private PKI); `connection.customCaOnly` trusts only these |
| `--client-cert PEM` | `FFT_SOVD_CLIENT_CERT` | `connection.clientCert` setting | Client certificate for mutual TLS; may hold the key too |
| `--client-key PEM` | `FFT_SOVD_CLIENT_KEY` | `connection.clientKey` setting | Private key for `--client-cert` |
| `--json` | | off | Print JSON instead of tables |
| `-v`, `--verbose` | | off | More output (for `flash`: requests, hashes, status changes, timings) |
| `--log-file [PATH]` | `FFT_SOVD_LOG_FILE` | off | Append to the activity log (see below) |
| `--no-config` | | off | Ignore the settings file |

Options work before or after the command. No server at hand? Start the local
test server with `server/start.sh` (see [server/README.md](../server/README.md)).

Save the servers you use, each with its own token and flash targets, and pick
one by name. The desktop app shows the same list on its connect screen and in
Settings:

```sh
fft-sovd servers add bench http://10.0.0.5:7690/sovd --token "$TOKEN"
fft-sovd servers add mock http://127.0.0.1:7690/sovd --upload-to apps/ota_manager --updates-on apps/ota_manager
fft-sovd servers list
fft-sovd --server bench overview
```

A saved server can carry its own certificates (`fft-sovd servers add gw
https://gw:7690/sovd --ca-cert gw-ca.pem --client-cert me.pem --client-key me.key`).
Sending a token over plain `http` to another machine prints a warning; the
app shows `⚠ http` next to the server.

## Commands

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
| `fft-sovd flash-blocks FOLDER\|ARCHIVE -t TARGET [--dry-run] [--pattern RE] [--expect-blocks 01,02,...]` | Flash one ECU from a folder or `.tar.gz` of hex files, one per block (see [Flashing blocks](#flashing-blocks-from-a-folder-or-targz)) |
| `fft-sovd snapshot COMPONENT [-o FILE\|DIR]` | Everything about one entity (offers, software version, all data values, faults) as one JSON document; the app's Export button writes the same |
| `fft-sovd diff BEFORE [AFTER] [--entity ENTITY] [--exit-code]` | What changed between two snapshots, or since BEFORE (read the entity now): software version, data values, faults, offers. The app's Compare button does the same |
| `fft-sovd bulk-data list\|download\|upload\|delete [--on ENTITY]` | Files an entity stores (uploaded packages, logs) by category; `delete CATEGORY --all` cleans up old uploads. The app's Files section does the same |
| `fft-sovd updates list\|show ID\|delete ID...\|prune [--on ENTITY]` | Updates registered on the server; `prune` deletes completed and failed ones |
| `fft-sovd config show\|get\|set\|reset\|path` | Settings shared with the desktop app |
| `fft-sovd completions bash\|zsh\|fish\|powershell\|elvish` / `fft-sovd man [--dir DIR]` | Shell completions and man pages, generated from the same definitions as `--help` |
| `fft-sovd log show [-n N] [--category K] [--source app\|cli] [--grep TEXT] [--follow]` | Read the activity log the app and the CLI write; `log path` prints where it is |

`fft-sovd --help` explains the workflow, entity paths and environment
variables; `fft-sovd <command> --help` explains each command with examples.

## Examples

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

## Flash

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
| `--phase-timeout` | `flash.phaseTimeoutSecs` (1800) | Give up on a phase after this many seconds; `0` waits forever |
| `--lost-contact` | `flash.lostContactSecs` (120) | Keep retrying failed status requests (timeouts, connection errors, `5xx`) this long before reporting lost contact |
| `--no-cleanup` | `flash.cleanup` (clean up) | Leave the registered update and the uploaded file on the server after a failed or cancelled flash |
| `--no-version-check` | off | Skip reading the target's `sw.version` before and after |
| `--expect-version` | none | Fail (exit code 6) unless the target reports this `sw.version` afterwards |
| `--require-version-change` | `flash.requireVersionChange` (off) | Fail when `sw.version` is the same afterwards |
| `--signature-file` | `sha256:<hex>` of the package | Send this file's text as the manifest's `file_signature` (vendor signature) |
| `--no-hex-check` | `flash.validateHex` (check) | Skip checking `.hex`/`.ihex`/`.ihx` packages as Intel HEX (record checksums, EOF record, no address written twice) |
| `-v`, `--verbose` | off | Also print every request, the package hash, each status change and phase timings |
| `--dry-run` | off | Print the package size, SHA-256, Intel HEX check, installed version, where it would go (and whether that updates collection exists) and the signature; send nothing |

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
`executing`, `completed`, `failed`, `cancelled`.

What happens when things go wrong:

- **No updates collection** where `--updates-on` points: the flash stops
  before uploading anything (exit 2). With vehicle level (the default) and no
  `/updates` there, the entity of `--upload-to` is used if it has one, as on
  the OpenSOVD gateway (`apps/ota_manager`).
- **The server stops answering** while a phase runs: the status is polled
  again with growing pauses (up to 15 s). After `--lost-contact` seconds the
  flash ends as failed with "lost contact", since the ECU may still be
  flashing. Check `fft-sovd updates show <id>` before flashing again.
- **The status stays missing** (404) for 10 polls in a row: the flash fails.
- **Ctrl-C before `execute`** cancels the flash and removes the update and
  the uploaded file from the server.
- **Ctrl-C during `execute`** only stops watching: the ECU keeps flashing, so
  the update is left on the server.
- **The server reports a failed phase**: the update and file are removed.

## Batch flashing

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

## Flashing blocks from a folder or .tar.gz

`fft-sovd flash-blocks` (alias `blocks`) flashes one ECU from a folder or a
`.tar.gz` / `.tgz` / `.tar` archive that holds one hex file per flash block.
The hex id in each file name says which block a file is:

| File name | Block | Why |
|---|---|---|
| `BCM_8W0907_0x1A.hex` | `0x1A` | a part written `0x..` wins |
| `BCM_block1A.hex`, `BCM_blk1A.hex` | `0x1A` | so does `block..` / `blk..` |
| `BCM_1A.hex` | `0x1A` | the only part of 2 to 8 hex digits |
| `BCM_20241201_02.hex` (with `BCM_20241201_01.hex`, ...) | `0x02` | parts that every file shares (date, part number) are ignored |
| `cafe_0040.hex` | `0x40` | a part with a digit beats a word like `CAFE` |
| `BCM_app.hex` | none | reported, nothing is flashed |
| `BCM_12_34.hex` (alone) | none | two candidates, reported |

The name is split at every character that is not a letter or digit, and the
extension is left out. Hidden files, macOS `._` files and `__MACOSX` are
skipped; other files are listed as ignored; folders are searched 4 levels deep
(an archive usually has one top folder).

```sh
fft-sovd flash-blocks ./BCM_4.3.0/ -t bcm --dry-run     # show the mapping, flash nothing
fft-sovd flash-blocks BCM_4.3.0.tar.gz -t bcm --expect-blocks 01,02,03,1A,40
fft-sovd flash-blocks fw.tgz -t bcm --pattern '_B(?P<block>[0-9A-F]{2})_'
```

The mapping is printed first, in block order:

```text
Archive BCM_4.3.0.tar.gz
#  BLOCK  FILE                           SIZE       ADDRESSES              TARGET  NOTE
1  0x01   BCM_4.3.0/BCM_8W0907_0x01.hex  64.0 KiB   0x00000000-0x0000FFFF  bcm
2  0x02   BCM_4.3.0/BCM_8W0907_0x02.hex  402.3 KiB  0x00010000-0x00074A4F  bcm
...
ignored  BCM_4.3.0/release-notes.pdf
```

Nothing is flashed when a hex file has no block id, two files have the same
block, a block of `--expect-blocks` (setting `flash.expectedBlocks`) is
missing, a `.hex` file is not valid Intel HEX (bad record checksum, no
end-of-file record, an address written twice) or two files write the same
addresses (setting `flash.validateHex` turns these checks off). The
ADDRESSES column shows the range each file writes.

Block ids found only as a bare hex part of the name (`BCM_1A.hex`, marked
`id guessed from name`) are asked about on a terminal; scripts must pass
`--yes`, or set the naming with `--pattern` or a `0x`/`block` prefix. Otherwise each block is flashed like
`fft-sovd flash`, one after the other, as a [batch](#batch-flashing) (same
output, `--json` events, `--continue-on-error`, `--no-version-check`, activity
log). The update on the server is named `bcm block 0x1A (BCM_8W0907_0x1A.hex)`.
The hex files are uploaded as they are.

Archives are unpacked into a temporary folder that is removed afterwards. Only
plain files and folders are unpacked: entries with absolute paths or `..` stop
the run, links and device files are skipped, and an archive may hold at most
10,000 entries and 4 GiB.

Options and settings:

| Option | Setting | Default | |
|---|---|---|---|
| `--pattern RE` | `flash.blockPattern` | built-in rules above | Regex on the file name; its `block` group, or first group, is the hex id |
| `--expect-blocks 01,02` | `flash.expectedBlocks` | no check | Blocks that must all be there |
| `--ext hex,s19` | `flash.blockExtensions` | `["hex"]` | File types that hold a block |
| `--block-target T` | `flash.blockTarget` | `{target}` | Entity each block goes to; `{target}` is `-t`, `{block}` the id (`1A`), e.g. `{target}-{block}` |

`--upload-to`, `--updates-on`, `--category`, `--automated` / `--stepwise`
work as for `flash`. List settings take JSON:
`fft-sovd config set flash.expectedBlocks '["01","02","03","1A","40"]'`.

In the app, drag a folder or archive anywhere onto the window, or use
**Blocks…** in the Batch card. The card lists each block with its file, the
problems that stop the run, and the ignored files; **Flash N blocks** runs it
on the target ECU of the flash form (changing the target maps again). The
block settings are under Settings → Block sets. Dropping a `.json` opens it as
a batch plan; dropping any other single file makes it the flash package.

## Settings (shared with the app)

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

### Tokens in the Keychain / keyring / Credential Manager

Tokens saved through `fft-sovd config set connection.token`, `fft-sovd servers
add --token` or the app's Settings do not stay in `settings.json`: they go to
the macOS Keychain, the Windows Credential Manager, or on Linux to the Secret
Service (GNOME Keyring, KWallet), under the service `fft-sovd-client`. The file then holds a
reference such as `keyring:default` or `keyring:server/lab`, which the app and
the CLI both resolve when connecting. Removing a token or a saved server
deletes its keyring entry.

Where no keyring is available (e.g. a headless server without a Secret
Service), the token stays in the file and the CLI prints a warning. To keep
tokens in the file on purpose, `fft-sovd config set connection.keyring false`
or set `FFT_SOVD_NO_KEYRING=1`. A plain token already in the file moves to
the keyring the next time the settings are saved.

## Activity log (profiling)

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

## Exit codes and output

- Errors go to stderr as `error: ...`. Exit codes:

  | Code | Meaning |
  | --- | --- |
  | `0` | Success |
  | `1` | Other errors (output, `diff` found differences, some files not deleted) |
  | `2` | Bad arguments, settings, plan, certificate or package files (also invalid Intel HEX, unconfirmed guessed blocks) |
  | `3` | The server could not be reached or stopped answering (timeouts, connection errors, lost contact while flashing) |
  | `4` | The server answered with an error (4xx/5xx, unexpected response, update id taken) |
  | `5` | A flash, batch step or operation ran and failed (failed phase, phase timeout, missing status, package changed) |
  | `6` | The flash completed but `sw.version` shows it did not take (`--expect-version`, `--require-version-change`) |
  | `130` | Stopped with Ctrl-C (during `execute` the ECU may still be flashing) |

- Tables go to stdout. With `--json`, stdout carries only JSON (pretty-printed
  for queries, one object per line for `flash`), so it can be piped into `jq`
  or parsed by another program.


To call the CLI from another application, see [integrate-cli.md](integrate-cli.md).

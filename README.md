# fft-sovd-client

Read diagnostics from and flash ECUs over SOVD (ISO 17978), from a desktop app
or the `fft-sovd` command line. Works with
[Eclipse OpenSOVD](https://github.com/eclipse-opensovd/opensovd) gateways and
servers. macOS, Windows and Ubuntu 22.04+.

![The app after flashing the Body Control Module](docs/screenshots/flash-light.webp)

## Install

Download from the [latest release](https://github.com/FabianRiegsinger/fft-sovd-client/releases/latest):

| | Desktop app | CLI |
| --- | --- | --- |
| macOS | `fft-sovd-client_*_universal.dmg` | `fft-sovd-*-universal-macos.zip` |
| Windows | `fft-sovd-client_*_x64-setup.exe` | `fft-sovd-*-x86_64-windows.zip` |
| Ubuntu / Debian | `fft-sovd-client_*_amd64.deb` | `fft-sovd-*-x86_64-linux.zip` |
| Any x86_64 Linux | `fft-sovd-client_*_amd64.AppImage` | `fft-sovd-*-x86_64-linux.zip` |

On Ubuntu: `sudo apt install ./fft-sovd-client_*_amd64.deb`. The CLI zip holds
the `fft-sovd` binary (put it on your `PATH`), man pages and shell completions.
The macOS and Windows builds are unsigned: if macOS blocks the app, allow it
under System Settings > Privacy & Security, and for the CLI run
`xattr -d com.apple.quarantine fft-sovd` once; on Windows, choose
**More info > Run anyway** when SmartScreen warns.

No SOVD server at hand? `server/start.sh` starts a local test server with
flashable demo ECUs at `http://127.0.0.1:7690/sovd` ([details](server/README.md)).

## Use the app

1. **Connect.** Enter the server URL (or pick a saved server) and press **Connect**.
2. **Inspect.** Pick a component on the left. Its software version, data
   values, operations and faults (with **Clear**) show in the narrow column on
   the right.
3. **Flash.** Flashing takes the middle of the window: **Choose file…**, check
   the target ECU and press **Start flashing**. The large panel beside it shows
   each stage, the software version before and after, and the verbose log.

To flash several ECUs in one go, use **Add to batch** and **Run batch**; plans
can be saved and reopened, and the CLI runs the same files.

![Batch flashing three ECUs](docs/screenshots/batch.webp)

To flash one ECU block by block, drag a folder or `.tar.gz` of hex files onto
the window (or use **Blocks…**). The hex id in each file name says which block
it is (`BCM_0x1A.hex`, `BCM_block1A.hex`, `BCM_1A.hex`); the app lists the
files in block order and refuses to flash while a file has no block, two files
share one, or an expected block is missing. See
[Flashing blocks](docs/cli.md#flashing-blocks-from-a-folder-or-targz).

![Five hex files of an archive mapped to their blocks](docs/screenshots/blocks.webp)

Settings: **Cmd+,** (macOS) or **Ctrl+,** (Windows, Linux). Activity log: **Cmd/Ctrl+L**.
Dark mode follows the system.

<details>
<summary>Dark mode</summary>

![The app in dark mode](docs/screenshots/flash-dark.webp)

</details>

## Use the CLI

```sh
export FFT_SOVD_URL=http://127.0.0.1:7690/sovd   # or --url; token: FFT_SOVD_TOKEN
fft-sovd overview                                # components, versions, fault counts
fft-sovd data values components/bcm              # all data values of one ECU
fft-sovd faults list components/bcm
fft-sovd flash fw.bin --target bcm               # upload, prepare and flash
fft-sovd batch plan.json                         # flash several ECUs from a plan
fft-sovd flash-blocks fw.tar.gz -t bcm --dry-run # map hex files to blocks, then drop --dry-run
```

Add `--json` for machine-readable output (exit code `0` on success, `1` on
error). `fft-sovd --help` and `fft-sovd <command> --help` list every command
and option. The app and the CLI share one settings file and saved servers
(`fft-sovd servers add NAME URL`, then `fft-sovd --server NAME ...`).

## More

- [CLI reference](docs/cli.md): every command, flash options, batch plans,
  settings, keyring tokens, activity log
- [Integrate the CLI into another application](docs/integrate-cli.md): a
  copy-paste prompt for your coding assistant
- [Development](docs/development.md): build from source, layout, releases

MIT licensed.

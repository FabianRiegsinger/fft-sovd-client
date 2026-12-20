# Integrate the CLI into an existing application

Full option reference: [cli.md](cli.md).

Copy this prompt into your coding assistant (Claude Code or similar), opened
in the application you want to extend. Fill in the parts in `<...>`.

````text
Integrate the `fft-sovd` command line tool into this application so it can
read diagnostics from and flash ECUs over SOVD (ISO 17978).

About the tool:
- `fft-sovd` is a standalone binary (release zips for Linux x86_64, macOS and
  Windows at https://github.com/FabianRiegsinger/fft-sovd-client/releases, or built
  from https://github.com/FabianRiegsinger/fft-sovd-client with
  `cargo build --release -p fft-sovd-cli`). Do not reimplement SOVD; call the binary.
- Server URL comes from `--url` or the env var FFT_SOVD_URL
  (default http://localhost:7690/sovd); a bearer token from `--token` or
  FFT_SOVD_TOKEN. Prefer the env vars so the token never shows in process lists.
- Always pass `--json`. stdout is then pure JSON; errors go to stderr as
  `error: ...`; exit code 0 means success; 2 bad input, 3 unreachable server, 4 server error, 5 failed flash, 6 version check failed, 130 cancelled (see docs/cli.md, "Exit codes and output").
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
